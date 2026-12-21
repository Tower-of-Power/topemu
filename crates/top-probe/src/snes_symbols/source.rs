// SPDX-License-Identifier: MPL-2.0
//! Per-CPU SNES source-line maps and host source-text resolution.
//!
//! Each SNES processor (`SnesCpu::Scpu` 24-bit and `SnesCpu::Spc700` 16-bit)
//! owns an independent [`SnesSourceMap`] so 24-bit S-CPU addresses and 16-bit
//! SPC700 ARAM addresses never alias.

use super::{
    MAX_FILES, MAX_PATH, MAX_ROWS, SnesCpu, SnesImporter, SourceResolver, SymbolDiagnostic,
    SymbolDiagnosticKind,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};
use core::{cmp::Reverse, ops::Range};

const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_TOTAL_SOURCE_BYTES: usize = 8 * MAX_SOURCE_BYTES;

/// Resolved source coordinate for a SNES instruction address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceLocation<'a> {
    pub file: &'a str,
    pub line: u32,
    pub column: Option<u32>,
}

/// Source file metadata collected by an importer before committing to a map.
#[derive(Clone, Debug)]
pub(crate) struct RawSourceFile {
    pub path: String,
    pub comp_dir: Option<String>,
    pub crc32: Option<u32>,
    pub importer: SnesImporter,
    pub origin: String,
}

/// Source-line span collected by an importer before committing to a map.
#[derive(Clone, Debug)]
pub(crate) struct RawSourceRow {
    pub file: String,
    pub comp_dir: Option<String>,
    pub line: u32,
    pub column: Option<u32>,
    pub address: u32,
    pub len: u32,
    pub rom_offset: Option<u32>,
    pub importer: SnesImporter,
    pub origin: String,
}

#[derive(Clone, Debug)]
struct SourceFileEntry {
    path: String,
    comp_dir: Option<String>,
    crc32: Option<u32>,
    importer: SnesImporter,
    origin: String,
    code: BTreeMap<u32, Vec<Range<u32>>>,
    text: Option<Result<String, String>>,
}

#[derive(Clone, Debug)]
struct SourceSpan {
    start: u32,
    end: u32,
    file: usize,
    line: u32,
    column: Option<u32>,
    rom_offset: Option<u32>,
    max_end: u32,
}

/// Address-to-source-line map for one SNES processor (`S-CPU` or `SPC700`).
#[derive(Clone, Debug)]
pub struct SnesSourceMap {
    cpu: SnesCpu,
    files: Vec<SourceFileEntry>,
    paths: BTreeMap<String, usize>,
    spans: Vec<SourceSpan>,
    row_count: usize,
    read_bytes: usize,
}

impl SnesSourceMap {
    /// Create an empty source map partitioned for `cpu`.
    #[must_use]
    pub const fn new(cpu: SnesCpu) -> Self {
        Self {
            cpu,
            files: Vec::new(),
            paths: BTreeMap::new(),
            spans: Vec::new(),
            row_count: 0,
            read_bytes: 0,
        }
    }

    /// Processor space this map indexes.
    #[must_use]
    pub const fn cpu(&self) -> SnesCpu {
        self.cpu
    }

    /// Whether no source files and no line spans have been imported.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.spans.is_empty()
    }

    /// Whether at least one source row or source file is present.
    #[must_use]
    pub fn has_data(&self) -> bool {
        !self.is_empty()
    }

    /// Total number of recorded source-line rows.
    #[must_use]
    pub const fn row_count(&self) -> usize {
        self.row_count
    }

    /// Look up the source file, line, and optional column covering `pc`.
    /// Returns `None` if `pc` lies outside this CPU's address space or has no mapping.
    #[must_use]
    pub fn line_for(&self, pc: u32) -> Option<SourceLocation<'_>> {
        if pc > self.cpu.mask() {
            return None;
        }
        let last = self.spans.partition_point(|span| span.start <= pc);
        let span = self.spans[..last]
            .iter()
            .rev()
            .take_while(|span| span.max_end > pc)
            .find(|span| pc < span.end)?;
        let entry = self.files.get(span.file)?;
        Some(SourceLocation {
            file: entry.path.as_str(),
            line: span.line,
            column: span.column,
        })
    }

    /// Look up the source coordinate for a ROM file byte offset when the importer
    /// recorded ROM placement (`ld65` segments or `WLA-DX` v2/v3 mappings).
    #[must_use]
    pub fn line_for_rom_offset(&self, rom_offset: u32) -> Option<SourceLocation<'_>> {
        let span = self.spans.iter().find(|span| {
            span.rom_offset.is_some_and(|start| {
                let len = span.end.saturating_sub(span.start);
                rom_offset >= start && rom_offset.saturating_sub(start) < len
            })
        })?;
        let entry = self.files.get(span.file)?;
        Some(SourceLocation {
            file: entry.path.as_str(),
            line: span.line,
            column: span.column,
        })
    }

    /// All distinct instruction start addresses for this exact `file` and `line`.
    #[must_use]
    pub fn pcs_for(&self, file: &str, line: u32) -> Vec<u32> {
        self.code_at_or_after(file, line)
            .filter(|&(actual, _)| actual == line)
            .map_or_else(Vec::new, |(_, ranges)| {
                ranges.iter().map(|range| range.start).collect()
            })
    }

    /// The first line at or after `line` that has emitted code, and its address ranges.
    #[must_use]
    pub fn code_at_or_after(&self, file: &str, line: u32) -> Option<(u32, &[Range<u32>])> {
        let index = *self.paths.get(file)?;
        let entry = self.files.get(index)?;
        let (&actual, ranges) = entry.code.range(line..).next()?;
        Some((actual, ranges.as_slice()))
    }

    /// Resolve a recorded path verbatim, or by unique component-aligned suffix
    /// (for example a basename such as `"main.c"`).
    #[must_use]
    pub fn resolve_file(&self, file: &str) -> Option<&str> {
        if let Some((path, _)) = self.paths.get_key_value(file) {
            return Some(path.as_str());
        }
        let mut matches = self.paths.keys().filter(|path| {
            path.strip_suffix(file)
                .is_some_and(|prefix| prefix.ends_with(['/', '\\']))
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first.as_str())
    }

    /// Every recorded source path in lexicographical order.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.paths.keys().map(String::as_str)
    }

    /// Recorded CRC32 checksum for `file`, when provided by `WLA-DX`.
    #[must_use]
    pub fn file_crc32(&self, file: &str) -> Option<u32> {
        let index = *self.paths.get(file)?;
        self.files.get(index)?.crc32
    }

    /// Cached source text for `file`, or the error recorded when resolving it.
    /// Returns `None` if `file` is unknown or [`Self::load_sources`] has not been run yet.
    #[must_use]
    pub fn text(&self, file: &str) -> Option<Result<&str, &str>> {
        let index = *self.paths.get(file)?;
        let text = self.files.get(index)?.text.as_ref()?;
        Some(text.as_ref().map(String::as_str).map_err(String::as_str))
    }

    /// Record source text or a missing-source error for one file directly.
    /// Returns a structured [`SymbolDiagnostic`] when `text` is `Err`.
    #[must_use]
    pub fn set_text(
        &mut self,
        file: &str,
        text: Result<String, String>,
    ) -> Option<SymbolDiagnostic> {
        let index = *self.paths.get(file)?;
        let entry = self.files.get_mut(index)?;
        let diagnostic = match &text {
            Ok(_) => None,
            Err(reason) => Some(SymbolDiagnostic {
                importer: entry.importer,
                origin: entry.origin.clone(),
                kind: SymbolDiagnosticKind::MissingSource {
                    path: entry.path.clone(),
                    reason: reason.clone(),
                },
            }),
        };
        entry.text = Some(text);
        diagnostic
    }

    /// Resolve every unloaded source file through `resolver`, caching loaded text
    /// and emitting a typed [`SymbolDiagnosticKind::MissingSource`] diagnostic for
    /// each file that cannot be read or exceeds the debugger cache limit.
    #[must_use]
    pub fn load_sources(&mut self, resolver: &mut dyn SourceResolver) -> Vec<SymbolDiagnostic> {
        let mut diagnostics = Vec::new();
        for entry in &mut self.files {
            if entry.text.is_some() {
                continue;
            }
            let limit = MAX_TOTAL_SOURCE_BYTES
                .saturating_sub(self.read_bytes)
                .min(MAX_SOURCE_BYTES);
            let result = if limit == 0 {
                Err(String::from("source cache size limit reached"))
            } else {
                match resolver.read_source(&entry.path, entry.comp_dir.as_deref(), limit) {
                    Ok(text) if text.len() > limit => {
                        Err(String::from("source file exceeds debugger size limit"))
                    }
                    Ok(text) => {
                        self.read_bytes = self.read_bytes.saturating_add(text.len());
                        Ok(text)
                    }
                    Err(reason) => Err(reason),
                }
            };
            if let Err(reason) = &result {
                diagnostics.push(SymbolDiagnostic {
                    importer: entry.importer,
                    origin: entry.origin.clone(),
                    kind: SymbolDiagnosticKind::MissingSource {
                        path: entry.path.clone(),
                        reason: reason.clone(),
                    },
                });
            }
            entry.text = Some(result);
        }
        diagnostics
    }

    pub(super) fn append(
        &mut self,
        files: Vec<RawSourceFile>,
        rows: Vec<RawSourceRow>,
    ) -> Result<usize, &'static str> {
        if self.row_count.saturating_add(rows.len()) > MAX_ROWS {
            return Err("too many source rows");
        }
        let mut new_paths = BTreeSet::new();
        for file in &files {
            if !valid_path(&file.path) {
                return Err("invalid or oversized source path");
            }
            if !self.paths.contains_key(&file.path) {
                let _ = new_paths.insert(file.path.as_str());
            }
        }
        for row in &rows {
            if !valid_path(&row.file) {
                return Err("invalid or oversized source path");
            }
            if !self.paths.contains_key(&row.file) {
                let _ = new_paths.insert(row.file.as_str());
            }
        }
        if self.files.len().saturating_add(new_paths.len()) > MAX_FILES {
            return Err("too many source files");
        }
        for file in files {
            let _ = self.ensure_file(
                file.path,
                file.comp_dir,
                file.crc32,
                file.importer,
                file.origin,
            );
        }
        let bus_limit = self.cpu.mask().saturating_add(1);
        let mut added = 0usize;
        for row in rows {
            if row.line == 0 || row.address > self.cpu.mask() {
                continue;
            }
            let file_id = self.ensure_file(row.file, row.comp_dir, None, row.importer, row.origin);
            let len = row.len.max(1);
            let start = row.address;
            let end = start.saturating_add(len).min(bus_limit);
            if start >= end {
                continue;
            }
            let entry = &mut self.files[file_id];
            let ranges = entry.code.entry(row.line).or_default();
            ranges.push(start..end);
            ranges.sort_unstable_by_key(|range| (range.start, Reverse(range.end)));
            ranges.dedup_by_key(|range| range.start);
            self.spans.push(SourceSpan {
                start,
                end,
                file: file_id,
                line: row.line,
                column: row.column,
                rom_offset: row.rom_offset,
                max_end: end,
            });
            added = added.saturating_add(1);
        }
        self.row_count = self.row_count.saturating_add(added);
        self.spans.sort_by_key(|span| span.start);
        let mut max_end = 0u32;
        for span in &mut self.spans {
            max_end = max_end.max(span.end);
            span.max_end = max_end;
        }
        Ok(added)
    }

    fn ensure_file(
        &mut self,
        path: String,
        comp_dir: Option<String>,
        crc32: Option<u32>,
        importer: SnesImporter,
        origin: String,
    ) -> usize {
        if let Some(&id) = self.paths.get(&path) {
            let entry = &mut self.files[id];
            if entry.comp_dir.is_none() {
                entry.comp_dir = comp_dir;
            }
            if entry.crc32.is_none() {
                entry.crc32 = crc32;
            }
            return id;
        }
        let id = self.files.len();
        self.paths.insert(path.clone(), id);
        self.files.push(SourceFileEntry {
            path,
            comp_dir,
            crc32,
            importer,
            origin,
            code: BTreeMap::new(),
            text: None,
        });
        id
    }
}

fn valid_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_PATH && !path.contains('\0')
}
