// SPDX-License-Identifier: MPL-2.0
//! `cc65` / `ca65` / `ld65 --dbgfile` (version 2) importer for Atari Lynx 65SC02.
//!
//! Parses `version`, `file`, `mod`, `seg`, `span`, `line`, `scope`, `sym`, and
//! optional `csym` records into 16-bit 65SC02 symbols and [`SourceLines`].
//!
//! - Segment `start` plus span `start` resolves each source line span to a
//!   16-bit physical 65SC02 bus address (`$0000`–`$FFFF`).
//! - C source lines (`type=1`) take precedence over generated assembly lines
//!   (`type=0` or omitted) when both cover the same span; pure assembly lines
//!   (such as `mailbox.s`) are imported directly.
//! - Uninitialized `rw` segments without output file offsets (`BSS`/`ZP`) and
//!   Lynx container header segments (`EXEHDR`, `BLLHDR`, `DIRECTORY`) do not
//!   emit executable source line spans.
//! - Scoped symbols are qualified with `::` (`scope::name`) and cheap locals
//!   with `:` (`parent:@local`). Labels are inserted before equates so code
//!   labels win display precedence at equal addresses.

use super::{
    SourceLines,
    source::{MAX_FILES, MAX_ROWS},
};
use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

/// Largest `ld65 --dbgfile` text sidecar accepted by the debugger.
pub(super) const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;
const MAX_PATH: usize = 4096;
const BUS_END: u64 = 0xffff;

pub(super) struct ParsedDbg {
    pub entries: Vec<(u32, String, Option<String>)>,
    pub lines: SourceLines,
    pub warnings: Vec<String>,
}

/// Returns `true` when `text` opens with an `ld65 --dbgfile` `version` record.
#[must_use]
pub(super) fn detect(text: &str) -> bool {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| line.starts_with("version\t"))
}

struct Module {
    file: Option<u32>,
}

struct Segment {
    name: String,
    start: u64,
    ooffs: Option<u32>,
    is_rw: bool,
}

struct Span {
    segment: u32,
    start: u64,
    size: u32,
}

struct Scope {
    name: String,
    parent: Option<u32>,
    module: Option<u32>,
}

struct SymRecord {
    name: String,
    value: u64,
    scope: Option<u32>,
    parent: Option<u32>,
    def_line: Option<u32>,
    is_equ: bool,
}

struct CsymRecord {
    name: String,
    sym_id: u32,
    scope: Option<u32>,
}

struct LineRecord {
    file: u32,
    number: u32,
    kind: u32,
    spans: Vec<u32>,
}

#[derive(Default)]
struct Db {
    files: BTreeMap<u32, String>,
    mods: BTreeMap<u32, Module>,
    segments: BTreeMap<u32, Segment>,
    spans: BTreeMap<u32, Span>,
    scopes: BTreeMap<u32, Scope>,
    syms: BTreeMap<u32, SymRecord>,
    csyms: Vec<CsymRecord>,
    lines: Vec<LineRecord>,
    line_files: BTreeMap<u32, u32>,
    warnings: Vec<String>,
}

pub(super) fn parse(text: &str) -> Result<ParsedDbg, String> {
    if text.len() > MAX_BYTES {
        return Err("cc65 debug file exceeds the debugger's size limit".into());
    }
    let mut db = Db::default();
    let mut versioned = false;
    for (idx, record) in text.lines().enumerate() {
        let line_no = idx + 1;
        if record.trim().is_empty() {
            continue;
        }
        let Some((kind, rest)) = record.split_once('\t') else {
            return Err(format!(
                "line {line_no}: expected tab-separated ld65 record"
            ));
        };
        let pairs = split_pairs(rest);
        if kind == "version" {
            match get_u64(&pairs, "major") {
                Some(2) => versioned = true,
                Some(other) => {
                    return Err(format!(
                        "line {line_no}: unsupported ld65 debug info major version {other}"
                    ));
                }
                None => {
                    return Err(format!(
                        "line {line_no}: missing major version in ld65 header"
                    ));
                }
            }
            continue;
        }
        db.ingest(line_no, kind, &pairs)?;
    }
    if !versioned {
        return Err("missing ld65 'version' record".into());
    }
    db.finish()
}

impl Db {
    fn ingest(&mut self, line_no: usize, kind: &str, pairs: &[(&str, &str)]) -> Result<(), String> {
        match kind {
            "file" => self.ingest_file(line_no, pairs)?,
            "mod" => self.ingest_mod(line_no, pairs),
            "seg" => self.ingest_seg(line_no, pairs),
            "span" => self.ingest_span(line_no, pairs),
            "scope" => self.ingest_scope(line_no, pairs),
            "sym" => self.ingest_sym(line_no, pairs)?,
            "csym" => self.ingest_csym(pairs),
            "line" => self.ingest_line(line_no, pairs)?,
            "info" | "lib" | "type" => {}
            _ => self.warnings.push(format!(
                "line {line_no}: skipped unknown ld65 record '{kind}'"
            )),
        }
        Ok(())
    }

    fn ingest_file(&mut self, line_no: usize, pairs: &[(&str, &str)]) -> Result<(), String> {
        let (Some(id), Some(name)) = (get_u32(pairs, "id"), get_quoted(pairs, "name")) else {
            self.warnings
                .push(format!("line {line_no}: invalid ld65 file record"));
            return Ok(());
        };
        if name.is_empty() || name.len() > MAX_PATH || name.contains('\0') {
            return Err(format!("line {line_no}: invalid or oversized source path"));
        }
        if self.files.len() >= MAX_FILES && !self.files.contains_key(&id) {
            return Err(format!("line {line_no}: too many source files"));
        }
        self.files.insert(id, name.to_string());
        Ok(())
    }

    fn ingest_mod(&mut self, line_no: usize, pairs: &[(&str, &str)]) {
        let Some(id) = get_u32(pairs, "id") else {
            self.warnings
                .push(format!("line {line_no}: invalid ld65 mod record"));
            return;
        };
        self.mods.insert(
            id,
            Module {
                file: get_u32(pairs, "file"),
            },
        );
    }

    fn ingest_seg(&mut self, line_no: usize, pairs: &[(&str, &str)]) {
        let (Some(id), Some(start)) = (get_u32(pairs, "id"), get_u64(pairs, "start")) else {
            self.warnings
                .push(format!("line {line_no}: invalid ld65 seg record"));
            return;
        };
        let name = get_quoted(pairs, "name").unwrap_or("").to_string();
        self.segments.insert(
            id,
            Segment {
                name,
                start,
                ooffs: get_u32(pairs, "ooffs"),
                is_rw: get_field(pairs, "type") == Some("rw"),
            },
        );
    }

    fn ingest_span(&mut self, line_no: usize, pairs: &[(&str, &str)]) {
        let (Some(id), Some(segment), Some(start), Some(size)) = (
            get_u32(pairs, "id"),
            get_u32(pairs, "seg"),
            get_u64(pairs, "start"),
            get_u32(pairs, "size"),
        ) else {
            self.warnings
                .push(format!("line {line_no}: invalid ld65 span record"));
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

    fn ingest_scope(&mut self, line_no: usize, pairs: &[(&str, &str)]) {
        let Some(id) = get_u32(pairs, "id") else {
            self.warnings
                .push(format!("line {line_no}: invalid ld65 scope record"));
            return;
        };
        self.scopes.insert(
            id,
            Scope {
                name: get_quoted(pairs, "name").unwrap_or("").to_string(),
                parent: get_u32(pairs, "parent"),
                module: get_u32(pairs, "mod"),
            },
        );
    }

    fn ingest_sym(&mut self, line_no: usize, pairs: &[(&str, &str)]) -> Result<(), String> {
        if get_field(pairs, "type") == Some("imp") {
            return Ok(());
        }
        let Some(value) = get_u64(pairs, "val") else {
            return Ok(());
        };
        let (Some(id), Some(name)) = (get_u32(pairs, "id"), get_quoted(pairs, "name")) else {
            self.warnings
                .push(format!("line {line_no}: invalid ld65 sym record"));
            return Ok(());
        };
        if name.is_empty() || name.len() > MAX_PATH || name.contains('\0') {
            return Err(format!("line {line_no}: invalid or oversized symbol name"));
        }
        if self.syms.len() >= MAX_SYMBOLS && !self.syms.contains_key(&id) {
            return Err(format!("line {line_no}: too many symbols"));
        }
        let def_line = get_field(pairs, "def")
            .and_then(|list| list.split('+').next())
            .and_then(parse_u32);
        self.syms.insert(
            id,
            SymRecord {
                name: name.to_string(),
                value,
                scope: get_u32(pairs, "scope"),
                parent: get_u32(pairs, "parent"),
                def_line,
                is_equ: get_field(pairs, "type") == Some("equ"),
            },
        );
        Ok(())
    }

    fn ingest_csym(&mut self, pairs: &[(&str, &str)]) {
        if matches!(get_field(pairs, "sc"), Some("auto" | "reg")) {
            return;
        }
        let (Some(name), Some(sym_id)) = (get_quoted(pairs, "name"), get_u32(pairs, "sym")) else {
            return;
        };
        if name.is_empty() || name.len() > MAX_PATH || name.contains('\0') {
            return;
        }
        self.csyms.push(CsymRecord {
            name: name.to_string(),
            sym_id,
            scope: get_u32(pairs, "scope"),
        });
    }

    fn ingest_line(&mut self, line_no: usize, pairs: &[(&str, &str)]) -> Result<(), String> {
        let (Some(file), Some(number)) = (get_u32(pairs, "file"), get_u32(pairs, "line")) else {
            self.warnings
                .push(format!("line {line_no}: invalid ld65 line record"));
            return Ok(());
        };
        if let Some(id) = get_u32(pairs, "id") {
            self.line_files.insert(id, file);
        }
        if number == 0 {
            return Ok(());
        }
        let spans: Vec<u32> = get_field(pairs, "span")
            .map(|list| list.split('+').filter_map(parse_u32).collect())
            .unwrap_or_default();
        if spans.is_empty() {
            return Ok(());
        }
        if self.lines.len() >= MAX_ROWS {
            return Err(format!("line {line_no}: too many source lines"));
        }
        self.lines.push(LineRecord {
            file,
            number,
            kind: get_u32(pairs, "type").unwrap_or(0),
            spans,
        });
        Ok(())
    }

    fn qualify_scope(&self, mut scope: Option<u32>, leaf: &str) -> String {
        let mut chain = Vec::new();
        while let Some(found) = scope.and_then(|id| self.scopes.get(&id)) {
            if !found.name.is_empty() {
                chain.push(found.name.as_str());
            }
            scope = found.parent;
            if chain.len() >= 64 {
                break;
            }
        }
        chain.reverse();
        chain.push(leaf);
        chain.join("::")
    }

    fn qualify_sym(&self, sym: &SymRecord) -> String {
        if let Some(parent) = sym.parent.and_then(|id| self.syms.get(&id)) {
            format!(
                "{}:{}",
                self.qualify_scope(parent.scope, &parent.name),
                sym.name
            )
        } else {
            self.qualify_scope(sym.scope, &sym.name)
        }
    }

    fn sym_origin(&self, sym: &SymRecord) -> Option<String> {
        if let Some(file_id) = sym.def_line.and_then(|id| self.line_files.get(&id))
            && let Some(path) = self.files.get(file_id)
        {
            return Some(path.clone());
        }
        let mod_id = sym
            .scope
            .and_then(|id| self.scopes.get(&id))
            .and_then(|scope| scope.module)?;
        let file_id = self.mods.get(&mod_id)?.file?;
        self.files.get(&file_id).cloned()
    }

    fn finish(mut self) -> Result<ParsedDbg, String> {
        let entries = self.build_symbols();
        let lines = self.build_source_lines()?;
        Ok(ParsedDbg {
            entries,
            lines,
            warnings: self.warnings,
        })
    }

    fn build_symbols(&mut self) -> Vec<(u32, String, Option<String>)> {
        let mut entries = Vec::new();
        let mut outside = 0usize;
        let mut resolved_syms: BTreeMap<u32, (u32, String, Option<String>)> = BTreeMap::new();

        for equ_pass in [false, true] {
            for (&id, sym) in &self.syms {
                if sym.is_equ != equ_pass {
                    continue;
                }
                let Some(addr) = u32::try_from(sym.value)
                    .ok()
                    .filter(|&a| u64::from(a) <= BUS_END)
                else {
                    outside += 1;
                    continue;
                };
                let name = self.qualify_sym(sym);
                let origin = self.sym_origin(sym);
                resolved_syms.insert(id, (addr, name.clone(), origin.clone()));
                entries.push((addr, name, origin));
            }
        }

        for csym in &self.csyms {
            let Some((addr, sym_name, origin)) = resolved_syms.get(&csym.sym_id) else {
                continue;
            };
            let qualified = self.qualify_scope(csym.scope, &csym.name);
            if qualified != *sym_name {
                entries.push((*addr, qualified, origin.clone()));
            }
        }

        if outside != 0 {
            self.warnings.push(format!(
                "{outside} symbols above $FFFF are outside the 65SC02 address space and were skipped"
            ));
        }
        entries
    }

    fn build_source_lines(&mut self) -> Result<SourceLines, String> {
        let c_covered = self.collect_coverage(1);
        let asm_covered = self.collect_coverage(0);
        let mut lines = SourceLines::m65sc02();
        let mut outside = 0usize;
        let mut unresolved = 0usize;

        for kind_pass in [1u32, 0, 2] {
            for line in self.lines.iter().filter(|line| line.kind == kind_pass) {
                let Some(path) = self.files.get(&line.file) else {
                    unresolved += 1;
                    continue;
                };
                for &span_id in &line.spans {
                    let Some(span) = self.spans.get(&span_id) else {
                        unresolved += 1;
                        continue;
                    };
                    if span.size == 0 {
                        continue;
                    }
                    if kind_pass == 0 && span_covered(&c_covered, span) {
                        continue;
                    }
                    if kind_pass == 2
                        && (span_covered(&c_covered, span) || span_covered(&asm_covered, span))
                    {
                        continue;
                    }
                    let Some(seg) = self.segments.get(&span.segment) else {
                        unresolved += 1;
                        continue;
                    };
                    if seg.is_rw && seg.ooffs.is_none() {
                        continue;
                    }
                    if is_container_header_segment(&seg.name) {
                        continue;
                    }
                    let Some(addr) = seg.start.checked_add(span.start) else {
                        outside += 1;
                        continue;
                    };
                    if addr > BUS_END {
                        outside += 1;
                        continue;
                    }
                    let max_len = u32::try_from(0x1_0000 - addr).unwrap_or(0);
                    let len = span.size.min(max_len);
                    if len == 0 {
                        continue;
                    }
                    let Ok(addr_u32) = u32::try_from(addr) else {
                        outside += 1;
                        continue;
                    };
                    lines.add_listing_row(path, line.number, addr_u32, len)?;
                }
            }
        }

        if outside != 0 {
            self.warnings.push(format!(
                "{outside} source spans above $FFFF are outside the 65SC02 address space and were skipped"
            ));
        }
        if unresolved != 0 {
            self.warnings.push(format!(
                "{unresolved} ld65 source references named unknown files, segments, or spans"
            ));
        }
        Ok(lines)
    }

    fn collect_coverage(&self, kind: u32) -> BTreeMap<(u32, u64), u64> {
        let mut covered: BTreeMap<(u32, u64), u64> = BTreeMap::new();
        for line in self.lines.iter().filter(|line| line.kind == kind) {
            for span in line.spans.iter().filter_map(|id| self.spans.get(id)) {
                if span.size == 0 {
                    continue;
                }
                let end = covered.entry((span.segment, span.start)).or_insert(0);
                *end = (*end).max(span.start.saturating_add(u64::from(span.size)));
            }
        }
        covered
    }
}

fn is_container_header_segment(name: &str) -> bool {
    matches!(name, "EXEHDR" | "BLLHDR" | "DIRECTORY")
}

fn span_covered(covered: &BTreeMap<(u32, u64), u64>, span: &Span) -> bool {
    covered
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
