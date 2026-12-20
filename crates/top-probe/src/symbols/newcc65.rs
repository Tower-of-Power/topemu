// SPDX-License-Identifier: MPL-2.0
//! `newcc65` (`link65` / `ra65`) and `ld65 -m` linker `.map` importer for Atari Lynx 65SC02.
//!
//! Parses linker map sections (`Modules list:`, `Segment list:` / `Segments:`,
//! `Exports list:` / `Exports list by name:` / `Exports list by value:`,
//! `Symbols:` / `Global symbols:` / `Symbol table:`, and `Segment <NAME>:` blocks).
//! Segment tables are validated, and exported/global symbols with hexadecimal
//! addresses in `$0000`–`$FFFF` are imported into `Cpu::M65sc02`.

use super::TextSymbol;
use alloc::{format, string::String, vec::Vec};

/// Largest `newcc65` linker `.map` file accepted by the debugger.
pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;
const MAX_FIELD: usize = 4096;
const DETECTION_LINES: usize = 32;
const BUS_END: u64 = 0xffff;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Section {
    None,
    Modules,
    Segments,
    Symbols,
    Ignore,
}

/// Returns `true` when `text` contains a recognized `newcc65`/`link65` map section header.
#[must_use]
pub(super) fn detect(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(DETECTION_LINES)
        .any(|line| classify_header(line).is_some())
}

/// Parse a `newcc65`/`link65` linker `.map` file, returning `(entries, outside_count)`.
pub(super) fn parse(text: &str) -> Result<(Vec<TextSymbol<'_>>, usize), String> {
    if text.len() > MAX_BYTES {
        return Err("newcc65 map file exceeds the debugger's size limit".into());
    }
    let mut section = Section::None;
    let mut saw_section = false;
    let mut entries = Vec::new();
    let mut outside = 0usize;

    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with([';', '#']) || is_divider(trimmed) {
            continue;
        }
        if let Some(next) = classify_header(trimmed) {
            section = next;
            saw_section = true;
            continue;
        }
        let clean = strip_comment(trimmed).trim();
        if clean.is_empty() {
            continue;
        }
        match section {
            Section::None | Section::Modules | Section::Ignore => {}
            Section::Segments => {
                if is_column_header(clean) {
                    continue;
                }
                validate_segment_row(clean).map_err(|msg| format!("line {line_no}: {msg}"))?;
            }
            Section::Symbols => {
                if is_column_header(clean) {
                    continue;
                }
                let parsed =
                    parse_symbol_row(clean).map_err(|msg| format!("line {line_no}: {msg}"))?;
                for (name, value) in parsed {
                    let Some(address) = u32::try_from(value)
                        .ok()
                        .filter(|&a| u64::from(a) <= BUS_END)
                    else {
                        outside += 1;
                        continue;
                    };
                    if entries.len() == MAX_SYMBOLS {
                        return Err(format!("line {line_no}: too many symbols"));
                    }
                    entries.push(TextSymbol {
                        name,
                        address,
                        origin: None,
                    });
                }
            }
        }
    }

    if !saw_section {
        return Err("unrecognized newcc65 map format".into());
    }
    Ok((entries, outside))
}

fn classify_header(line: &str) -> Option<Section> {
    let lower = line.to_ascii_lowercase();
    if lower.starts_with("modules list:") || lower == "modules:" {
        Some(Section::Modules)
    } else if lower.starts_with("segment list:") || lower == "segments:" {
        Some(Section::Segments)
    } else if lower.starts_with("imports list:") || lower == "imports:" {
        Some(Section::Ignore)
    } else if lower.starts_with("exports list")
        || lower == "symbols:"
        || lower == "symbol table:"
        || lower == "global symbols:"
        || lower == "public symbols:"
        || (lower.starts_with("segment ") && lower.ends_with(':'))
    {
        Some(Section::Symbols)
    } else {
        None
    }
}

fn is_divider(line: &str) -> bool {
    !line.is_empty() && line.bytes().all(|b| matches!(b, b'-' | b'=' | b' '))
}

fn is_column_header(line: &str) -> bool {
    let mut fields = line.split_whitespace();
    let Some(first) = fields.next() else {
        return false;
    };
    let Some(second) = fields.next() else {
        return false;
    };
    (first.eq_ignore_ascii_case("name")
        && (second.eq_ignore_ascii_case("start") || second.eq_ignore_ascii_case("value")))
        || (first.eq_ignore_ascii_case("symbol")
            && (second.eq_ignore_ascii_case("address") || second.eq_ignore_ascii_case("value")))
}

fn strip_comment(line: &str) -> &str {
    let mut cut = line.len();
    for marker in [';', '#'] {
        if let Some(pos) = line.find(marker) {
            cut = cut.min(pos);
        }
    }
    &line[..cut]
}

fn validate_segment_row(line: &str) -> Result<(), &'static str> {
    // Support `TEXT : $0400 - $052A ($012B)` as well as `TEXT 000400 00052A 00012B 00001`.
    if let Some((name, rest)) = line.split_once(':') {
        let name = name.trim();
        if !is_valid_name(name) {
            return Err("invalid segment name");
        }
        let start = rest
            .split_whitespace()
            .next()
            .ok_or("missing segment start address")?;
        let _ = parse_hex_addr(start).ok_or("invalid segment start address")?;
        return Ok(());
    }
    let mut fields = line.split_whitespace();
    let name = fields.next().ok_or("missing segment name")?;
    let start = fields.next().ok_or("missing segment start address")?;
    if !is_valid_name(name) {
        return Err("invalid segment name");
    }
    let _ = parse_hex_addr(start).ok_or("invalid segment start address")?;
    Ok(())
}

fn parse_symbol_row(line: &str) -> Result<Vec<(&str, u64)>, &'static str> {
    if let Some((lhs, rhs)) = line.split_once('=') {
        let name = lhs.trim();
        if !is_valid_name(name) {
            return Err("invalid symbol name");
        }
        let addr_token = rhs
            .split_whitespace()
            .next()
            .ok_or("missing symbol address")?;
        let addr = parse_hex_addr(addr_token).ok_or("invalid hexadecimal address")?;
        return Ok(alloc::vec![(name, addr)]);
    }

    let tokens: Vec<&str> = line.split_whitespace().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        let first = tokens[i];
        let Some(&second) = tokens.get(i + 1) else {
            return Err("incomplete symbol entry");
        };
        if is_valid_name(first)
            && let Some(addr) = parse_hex_addr(second)
        {
            out.push((first, addr));
            i += 2;
            if let Some(&maybe_flag) = tokens.get(i)
                && is_symbol_attribute(maybe_flag)
            {
                i += 1;
            }
            continue;
        }
        if let Some(addr) = parse_hex_addr(first.strip_suffix(':').unwrap_or(first))
            && is_valid_name(second)
        {
            out.push((second, addr));
            i += 2;
            if let Some(&maybe_flag) = tokens.get(i)
                && is_symbol_attribute(maybe_flag)
            {
                i += 1;
            }
            continue;
        }
        return Err("unrecognized map symbol entry");
    }
    if out.is_empty() {
        return Err("empty map symbol row");
    }
    Ok(out)
}

fn is_symbol_attribute(token: &str) -> bool {
    if token.starts_with('(') && token.ends_with(')') && token.len() >= 3 {
        return true;
    }
    (1..=4).contains(&token.len())
        && token.bytes().all(|b| {
            matches!(
                b,
                b'R' | b'L' | b'A' | b'Z' | b'E' | b'G' | b'W' | b'I' | b'C'
            )
        })
}

fn is_valid_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_FIELD || name.contains('\0') {
        return false;
    }
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || matches!(first, b'_' | b'.' | b'@'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'@' | b'$' | b':'))
}

fn parse_hex_addr(token: &str) -> Option<u64> {
    if let Some(digits) = token
        .strip_prefix('$')
        .or_else(|| token.strip_prefix("0x"))
        .or_else(|| token.strip_prefix("0X"))
    {
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return u64::from_str_radix(digits, 16).ok();
        }
        return None;
    }
    if (2..=8).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return u64::from_str_radix(token, 16).ok();
    }
    None
}
