// SPDX-License-Identifier: MPL-2.0
//! Debugger records from vasm's old-format Motorola 68000 listing.
//!
//! The vasm manual documents `-L` and `-Lfmt=old` in [§2.1], Motorola
//! local-label scope in [§4.3], and raw binary output in [§18.3] (official).
//! The importer expects an old listing from the same flat `-Fbin` assembly
//! as the ROM, with absolute origins and addresses that are final before
//! 68000 bus masking. Wide listings omit scoped locals in vasm 2.0f. VOBJ is a
//! relocatable object format and ELF can carry DWARF, but using either for
//! this workflow would require matching the linked addresses to the binary.
//!
//! Record layout (single-source, verified with the vasm 2.0f fixture).
//!
//! - `F<id>:<decimal line>` starts a source line. Following
//!   `S<section>:<hex address>:` rows list emitted bytes in hex pairs.
//!   Contiguous byte rows for that occurrence form one source range. Gaps,
//!   reserved space without byte records and lines without bytes have no range.
//! - After the body, the Sections and Sources tables declare the IDs used
//!   above. Source records carry the original path, including any spaces.
//!   Only the main source (`F00`) and new source IDs introduced by a visible
//!   `include` with a matching path are mapped to files. Macro expansions use
//!   synthetic source IDs. In vasm 2.0f, `-no-msrcdebug` leaves the old listing
//!   unchanged. Expansion rows are skipped pending a reliable way to recover
//!   their call sites (U-0960).
//! - The Symbols table records absolute labels as `EXPR(decimal=hex) ... ABS`.
//!   Local rows include the parent scope before the local name. The debugger joins
//!   these as `Parent.loop` or `Parent.loop$`, preserving the local spelling.
//!   Equates and internal symbols are skipped. The success footer is required.
//!
//! [§2.1]: https://sun.hasenbraten.de/vasm/release/vasm.html#General-Assembler-Options
//! [§4.3]: https://sun.hasenbraten.de/vasm/release/vasm.html#General-Syntax-1
//! [§18.3]: https://sun.hasenbraten.de/vasm/release/vasm.html#General-12

use super::source::{BUS_SIZE, MAX_FILES, MAX_ROWS, SourceLines};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};

/// Bound the text sidecar before reading it from disk.
pub(super) const MAX_LISTING_BYTES: usize = 64 * 1024 * 1024;
const MAX_SECTIONS: usize = 4096;

enum Part {
    Body,
    Sections,
    Sources,
    Symbols,
    End,
}

struct Row<'a> {
    file: &'a str,
    section: &'a str,
    line: u32,
    address: u32,
    len: u32,
    record: usize,
}

struct SourceRow<'a> {
    file: &'a str,
    line: u32,
    text: &'a str,
}

#[derive(Default)]
struct Body<'a> {
    rows: Vec<Row<'a>>,
    source: Option<SourceRow<'a>>,
    includes: BTreeMap<&'a str, Option<&'a str>>,
    continuation: bool,
}

impl<'a> Body<'a> {
    fn read(&mut self, text: &'a str, record: usize) -> Result<(), &'static str> {
        if text.starts_with('F') {
            let source = source_row(text).ok_or("invalid source row")?;
            if !self.includes.contains_key(source.file) {
                if self.includes.len() == MAX_FILES {
                    return Err("too many source IDs");
                }
                let include = self
                    .source
                    .as_ref()
                    .and_then(|row| include_operand(row.text));
                self.includes.insert(source.file, include);
            }
            self.source = Some(source);
            self.continuation = false;
        } else {
            let source = self.source.as_ref().ok_or("bytes before source row")?;
            let (section, address, len) = byte_row(text.trim()).ok_or("invalid byte row")?;
            if self.continuation
                && let Some(previous) = self.rows.last_mut()
                && previous.section == section
                && u64::from(previous.address) + u64::from(previous.len) == u64::from(address)
            {
                previous.len += len;
                if previous.len > BUS_SIZE {
                    return Err("source range exceeds 68000 address space");
                }
            } else {
                if self.rows.len() == MAX_ROWS {
                    return Err("too many source rows");
                }
                self.rows.push(Row {
                    file: source.file,
                    section,
                    line: source.line,
                    address,
                    len,
                    record,
                });
            }
            self.continuation = true;
        }
        Ok(())
    }

    fn source_lines(
        self,
        sections: &BTreeSet<&str>,
        files: &BTreeMap<&str, &str>,
    ) -> Result<SourceLines, String> {
        let mut lines = SourceLines::default();
        for row in self.rows {
            if !sections.contains(row.section) {
                return Err(format!("line {}: unknown section ID", row.record));
            }
            let path = files
                .get(row.file)
                .ok_or_else(|| format!("line {}: unknown source ID", row.record))?;
            if row.file == "00"
                || self.includes.get(row.file).is_some_and(|include| {
                    include.is_some_and(|operand| matches_include(path, operand))
                })
            {
                lines
                    .add_listing_row(path, row.line, row.address, row.len)
                    .map_err(|error| format!("line {}: {error}", row.record))?;
            }
        }
        Ok(lines)
    }
}

pub(super) struct Listing {
    pub lines: SourceLines,
    pub entries: Vec<(u32, String)>,
}

pub(super) fn parse(listing: &str) -> Result<Listing, String> {
    if listing.len() > MAX_LISTING_BYTES {
        return Err("vasm listing exceeds the debugger's size limit".into());
    }
    let mut part = Part::Body;
    let mut sections = BTreeSet::new();
    let mut files = BTreeMap::new();
    let mut entries = Vec::new();
    let mut body = Body::default();
    for (index, line) in listing.lines().enumerate() {
        let record = index + 1;
        let error = |reason| format!("line {record}: {reason}");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        part = match (&part, trimmed) {
            (Part::Body, "Sections:") => Part::Sections,
            (Part::Sections, "Sources:") => Part::Sources,
            (Part::Sources, "Symbols:") => Part::Symbols,
            (Part::Symbols, "There have been no errors.") => Part::End,
            (Part::Body, _) => {
                body.read(line, record).map_err(error)?;
                Part::Body
            }
            (Part::Sections, _) => {
                let (id, _) =
                    declaration(trimmed, 'S').ok_or_else(|| error("invalid section entry"))?;
                if sections.len() == MAX_SECTIONS {
                    return Err(error("too many section declarations"));
                }
                if !sections.insert(id) {
                    return Err(error("duplicate section ID"));
                }
                Part::Sections
            }
            (Part::Sources, _) => {
                let (id, path) = declaration(line.trim_start(), 'F')
                    .ok_or_else(|| error("invalid source entry"))?;
                if files.len() == MAX_FILES {
                    return Err(error("too many source declarations"));
                }
                if files.insert(id, path).is_some() {
                    return Err(error("duplicate source ID"));
                }
                Part::Sources
            }
            (Part::Symbols, _) => {
                if let Some(entry) = label(line).map_err(error)? {
                    if entries.len() == MAX_ROWS {
                        return Err(error("too many symbols"));
                    }
                    entries.push(entry);
                }
                Part::Symbols
            }
            (Part::End, _) => return Err(error("unexpected text after listing footer")),
        };
    }
    if !matches!(part, Part::End) {
        return Err("expected a successful vasm -Lfmt=old listing".into());
    }

    let lines = body.source_lines(&sections, &files)?;
    Ok(Listing { lines, entries })
}

fn id(value: &str, prefix: char) -> Option<&str> {
    let digits = value.strip_prefix(prefix)?;
    (!digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_hexdigit())).then_some(digits)
}

fn declaration(line: &str, prefix: char) -> Option<(&str, &str)> {
    let (key, value) = line.split_once("  ")?;
    let value = value.trim_end();
    (!value.trim().is_empty()).then_some((id(key, prefix)?, value))
}

fn source_row(line: &str) -> Option<SourceRow<'_>> {
    let (file, rest) = line.split_once(':')?;
    let (number, text) = rest.split_once("       ").unwrap_or((rest, ""));
    let line = number.trim_end().parse().ok()?;
    (line != 0).then_some(SourceRow {
        file: id(file, 'F')?,
        line,
        text,
    })
}

fn include_operand(text: &str) -> Option<&str> {
    // Motorola syntax permits a label in column one or a colon-terminated label.
    let text_without_indent = text.trim_start();
    let (first, rest) = text_without_indent.split_once(char::is_whitespace)?;
    let (opcode, operand) = if text_without_indent.len() == text.len() || first.ends_with(':') {
        rest.trim_start().split_once(char::is_whitespace)?
    } else {
        (first, rest)
    };
    if !opcode.eq_ignore_ascii_case("include") {
        return None;
    }
    let operand = operand.trim_start();
    if let Some(quoted) = operand.strip_prefix('"') {
        quoted.split_once('"').map(|(path, _)| path)
    } else {
        operand
            .split(|ch: char| ch.is_whitespace() || ch == ';')
            .next()
    }
}

fn matches_include(path: &str, operand: &str) -> bool {
    // Include search paths can prepend directories to the name in the directive.
    let mut actual = path.rsplit(['/', '\\']).filter(|part| *part != ".");
    !operand.is_empty()
        && operand
            .rsplit(['/', '\\'])
            .filter(|part| *part != ".")
            .all(|part| actual.next() == Some(part))
}

fn byte_row(line: &str) -> Option<(&str, u32, u32)> {
    let (section, rest) = line.split_once(':')?;
    let (address, bytes) = rest.split_once(':')?;
    let mut len = 0;
    for byte in bytes.split_whitespace() {
        if byte.len() != 2 || !byte.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        len += 1;
    }
    (len > 0 && len <= BUS_SIZE).then_some((id(section, 'S')?, address32(address)?, len))
}

fn address32(hex: &str) -> Option<u32> {
    if !hex.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let mut value = u64::from_str_radix(hex, 16).ok()?;
    // The byte rows can print a sign-extended 32-bit origin as 16 hex digits.
    if value >= 0xffff_ffff_8000_0000 {
        value &= u64::from(u32::MAX);
    }
    u32::try_from(value).ok()
}

fn label(line: &str) -> Result<Option<(u32, String)>, &'static str> {
    let (definition, flags) = line.rsplit_once(')').ok_or("invalid symbol entry")?;
    if !flags.split_whitespace().any(|flag| flag == "ABS") {
        return Ok(None);
    }
    let (name, value) = definition
        .split_once(" EXPR(")
        .ok_or("invalid absolute symbol")?;
    let (_, hex) = value.split_once('=').ok_or("missing symbol address")?;
    let address =
        address32(hex.strip_prefix("0x").unwrap_or(hex)).ok_or("invalid symbol address")?;
    let mut names = name.split_whitespace();
    let first = names.next().ok_or("missing symbol name")?;
    let name = match names.next() {
        Some(local) if line.starts_with(' ') && names.next().is_none() => {
            let separator = if local.starts_with('.') { "" } else { "." };
            format!("{first}{separator}{local}")
        }
        Some(_) => return Err("invalid symbol name"),
        None => first.into(),
    };
    Ok(Some((address, name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::fmt::Write;

    #[test]
    fn declaration_tables_are_bounded_even_without_byte_rows() {
        for (marker, prefix, limit, reason) in [
            (
                "Sections:",
                'S',
                MAX_SECTIONS,
                "too many section declarations",
            ),
            ("Sources:", 'F', MAX_FILES, "too many source declarations"),
        ] {
            let mut listing = String::new();
            for heading in ["Sections:", "Sources:", "Symbols:"] {
                writeln!(listing, "{heading}").unwrap();
                if heading == marker {
                    for index in 0..=limit {
                        writeln!(listing, "{prefix}{index:02X}  name").unwrap();
                    }
                }
            }
            listing.push_str("There have been no errors.\n");
            let error = parse(&listing).err().unwrap();
            assert!(error.ends_with(reason), "{error}");
        }
    }
}
