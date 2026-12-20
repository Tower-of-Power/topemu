// SPDX-License-Identifier: MPL-2.0

use alloc::format;

use super::{ParseResult, Parsed};

#[derive(Clone, Copy)]
enum Format {
    TopEmu,
    GnuMap,
    Nm,
    Symdefs,
}

const GNU_HEADING: &str = "Linker script and memory map";

pub(super) fn parse(bytes: &[u8]) -> ParseResult<Parsed> {
    let text = core::str::from_utf8(bytes)
        .map_err(|_| "expected a UTF-8 symbol map or a bare ASD section")?;
    let format = detect(text)?;
    let mut parsed = Parsed::default();
    let mut in_map = false;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if matches!(format, Format::GnuMap) {
            if line == GNU_HEADING {
                in_map = true;
            }
            if line == "Cross Reference Table" {
                break;
            }
            if !in_map {
                continue;
            }
        }
        let entry =
            record(format, line).map_err(|detail| format!("line {}: {detail}", index + 1))?;
        if let Some((address, name)) = entry {
            parsed.symbol(name, address)?;
        }
    }
    Ok(parsed)
}

fn detect(text: &str) -> ParseResult<Format> {
    if text.starts_with("#<SYMDEFS>#") {
        return Ok(Format::Symdefs);
    }
    if text.lines().any(|line| line.trim() == GNU_HEADING) {
        return Ok(Format::GnuMap);
    }
    let mut lines = text.lines().map(str::trim);
    let first = lines
        .find(|line| !line.is_empty() && !line.starts_with(['#', ';']))
        .ok_or("empty symbol map")?;
    if first.split_whitespace().next() == Some("arm") {
        return Ok(Format::TopEmu);
    }
    let mut fields = first.split_whitespace();
    let columns = (fields.next(), fields.next(), fields.next());
    if matches!(columns, (Some(addr), Some(kind), Some(_)) if hex(addr).is_ok() && nm_kind(kind))
        || matches!(columns, (Some("U" | "v" | "w"), Some(_), None))
    {
        return Ok(Format::Nm);
    }
    Err("unrecognized 3DO symbol map".into())
}

fn record(format: Format, line: &str) -> Result<Option<(u32, &str)>, &'static str> {
    let line = if matches!(format, Format::TopEmu) {
        line.split('#').next().unwrap_or("").trim()
    } else {
        line
    };
    if line.is_empty() || line.starts_with(['#', ';']) {
        return Ok(None);
    }
    let mut fields = line.split_whitespace();
    let columns = (fields.next(), fields.next(), fields.next(), fields.next());
    let (address, name) = match (format, columns) {
        (Format::TopEmu, (Some("arm"), Some(address), Some(name), None)) => (address, name),
        (Format::GnuMap, (Some(address), Some(name), None, None))
            if address.starts_with("0x") && plain_symbol(name) =>
        {
            (address, name)
        }
        (Format::Symdefs, (Some(address), Some("A" | "D"), Some(name), None)) => {
            let value = if address.starts_with("0x") || address.starts_with("0X") {
                hex(address)?
            } else {
                address.parse().map_err(|_| "invalid Symdefs address")?
            };
            return Ok(Some((value, name)));
        }
        (Format::GnuMap, _)
        | (Format::Symdefs, (Some(_), Some("T" | "N"), Some(_), None))
        | (Format::Nm, (Some("U" | "v" | "w"), Some(_), None, None)) => return Ok(None),
        (Format::Nm, (Some(address), Some(kind), Some(name), None)) if nm_kind(kind) => {
            if !matches!(
                kind,
                "b" | "B" | "d" | "D" | "g" | "G" | "r" | "R" | "s" | "S" | "t" | "T" | "V" | "W"
            ) {
                return Ok(None);
            }
            (address, name)
        }
        _ => return Err("invalid symbol row"),
    };
    if mapping_symbol(name) {
        return Ok(None);
    }
    Ok(Some((hex(address)?, name)))
}

fn nm_kind(kind: &str) -> bool {
    matches!(kind.as_bytes(), [letter] if letter.is_ascii_alphabetic())
}

fn plain_symbol(name: &str) -> bool {
    !name.starts_with('.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'$'))
}

pub(super) fn mapping_symbol(name: &str) -> bool {
    matches!(name.split('.').next(), Some("$a" | "$d" | "$t" | "$x"))
}

fn hex(text: &str) -> Result<u32, &'static str> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("expected a hexadecimal ARM address");
    }
    u32::from_str_radix(digits, 16).map_err(|_| "address exceeds 32 bits")
}
