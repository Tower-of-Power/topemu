// SPDX-License-Identifier: MPL-2.0
//! `lyxass` and BLL symbol/equate file importer for Atari Lynx 65SC02.
//!
//! Accepts common Atari Lynx `lyxass` and BLL symbol/equate layouts:
//! - `name equ $addr` / `name: EQU 0xaddr` (case-insensitive `equ`)
//! - `name = $addr` / `name := $addr`
//! - `$addr name` / `0xaddr name` / `0400 name` (optional `:` after address)
//! - `name: $addr` / `name $addr`
//!
//! Comments beginning with `;`, `#`, or `//` (and column-0 `*` lines) are
//! ignored. Values above `$FFFF` are counted and reported as a warning rather
//! than truncated.

use super::TextSymbol;
use alloc::{format, string::String, vec::Vec};

/// Largest `lyxass`/BLL symbol file accepted by the debugger.
pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;
const MAX_FIELD: usize = 4096;
const BUS_END: u64 = 0xffff;

/// Returns `true` when the first non-empty, non-comment line matches a
/// `lyxass`/BLL symbol or equate record.
#[must_use]
pub(super) fn detect(text: &str) -> bool {
    let Some((_, raw, clean)) = records(text).next() else {
        return false;
    };
    if raw.contains("; addr,") || raw.contains("; const,") {
        return false;
    }
    parse_record(clean).is_ok()
}

/// Parse all `lyxass`/BLL symbols into 16-bit addresses, returning `(entries, outside_count)`.
pub(super) fn parse(text: &str) -> Result<(Vec<TextSymbol<'_>>, usize), String> {
    if text.len() > MAX_BYTES {
        return Err("lyxass/BLL symbol file exceeds the debugger's size limit".into());
    }
    let mut entries = Vec::new();
    let mut outside = 0usize;
    for (line_no, _, line) in records(text) {
        let (name, value) = parse_record(line).map_err(|msg| format!("line {line_no}: {msg}"))?;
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
    Ok((entries, outside))
}

fn records(text: &str) -> impl Iterator<Item = (usize, &str, &str)> {
    text.lines().enumerate().filter_map(|(idx, raw)| {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with([';', '#', '*']) || trimmed.starts_with("//") {
            return None;
        }
        let clean = strip_comment(trimmed).trim();
        (!clean.is_empty()).then_some((idx + 1, raw, clean))
    })
}

fn strip_comment(line: &str) -> &str {
    let mut cut = line.len();
    for marker in [";", "#", "//"] {
        if let Some(pos) = line.find(marker) {
            cut = cut.min(pos);
        }
    }
    &line[..cut]
}

fn parse_record(line: &str) -> Result<(&str, u64), &'static str> {
    if let Some((lhs, rhs)) = line.split_once('=') {
        let lhs = lhs.trim();
        let name = lhs.strip_suffix(':').unwrap_or(lhs).trim();
        validate_name(name)?;
        let value = parse_value(rhs.trim())?;
        return Ok((name, value));
    }

    let mut fields = line.split_whitespace();
    let (Some(first), Some(second)) = (fields.next(), fields.next()) else {
        return Err("expected symbol and address");
    };
    let third = fields.next();
    if fields.next().is_some() {
        return Err("unexpected trailing tokens in symbol record");
    }

    if let Some(val_token) = third {
        if !second.eq_ignore_ascii_case("equ") {
            return Err("expected EQU keyword");
        }
        let name = first.strip_suffix(':').unwrap_or(first);
        validate_name(name)?;
        let value = parse_value(val_token)?;
        return Ok((name, value));
    }

    // Two-token forms: `name: $addr`, `name $addr`, `$addr[:] name`, `0400[:] name`.
    if let Some(addr) = parse_prefixed_hex(first.strip_suffix(':').unwrap_or(first)) {
        validate_name(second)?;
        return Ok((second, addr));
    }
    if let Some(addr) = parse_prefixed_hex(second) {
        let name = first.strip_suffix(':').unwrap_or(first);
        validate_name(name)?;
        return Ok((name, addr));
    }
    let first_plain = first.strip_suffix(':').unwrap_or(first);
    if first_plain.len() >= 4
        && first_plain.bytes().all(|b| b.is_ascii_hexdigit())
        && validate_name(second).is_ok()
    {
        let addr =
            u64::from_str_radix(first_plain, 16).map_err(|_| "invalid hexadecimal address")?;
        return Ok((second, addr));
    }
    Err("unrecognized lyxass/BLL symbol record")
}

fn validate_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name.len() > MAX_FIELD || name.contains('\0') {
        return Err("invalid or oversized symbol name");
    }
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return Err("empty symbol name");
    };
    if !(first.is_ascii_alphabetic() || matches!(first, b'_' | b'.' | b'@')) {
        return Err("invalid symbol name");
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'@' | b'$' | b':')) {
        return Err("invalid symbol name");
    }
    Ok(())
}

fn parse_prefixed_hex(token: &str) -> Option<u64> {
    let digits = token
        .strip_prefix('$')
        .or_else(|| token.strip_prefix("0x"))
        .or_else(|| token.strip_prefix("0X"))?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(digits, 16).ok()
}

fn parse_value(token: &str) -> Result<u64, &'static str> {
    if let Some(value) = parse_prefixed_hex(token) {
        return Ok(value);
    }
    if let Some(hex) = token.strip_suffix('h').or_else(|| token.strip_suffix('H'))
        && !hex.is_empty()
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return u64::from_str_radix(hex, 16).map_err(|_| "invalid hexadecimal value");
    }
    if !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit()) {
        return token
            .parse::<u64>()
            .map_err(|_| "decimal value out of range");
    }
    Err("invalid symbol address or value")
}
