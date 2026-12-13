// SPDX-License-Identifier: MPL-2.0
//! Z80 assembler sidecars.
//!
//! 1. `SjASMPlus` `--sym` writes `name: EQU 0xHEX` for both constants and
//!    addresses. Their origin is recorded as the symbol file.
//!    Confidence: single producer, verified with the 1.24.1 fixture [1].
//! 2. `SjASMPlus` SLD version 1 starts with a version line and uses eight
//!    pipe-delimited fields. `T` rows identify an instruction start by
//!    decimal address, page and top-level source file and line. Column suffixes
//!    and macro definition coordinates are ignored. The exporter requires a
//!    virtual device. Trace coordinates describe instruction starts [1].
//! 3. The z88dk variant of z80asm uses
//!    `name = $HEX ; type, scope, def, module, section, file:line` in its
//!    map and symbol outputs. Only address rows are imported. A linked map
//!    supplies final addresses; a standalone symbol table may be section-relative.
//!    Confidence: public format description [2], verified with the 2.4 fixtures.
//! 4. Mega Drive physical Z80 RAM is $0000–$1FFF and mirrors at
//!    $2000–$3FFF [3]. Symbols outside resident RAM are kept at their authored
//!    address and flagged. SLD traces are used only within the RAM aperture,
//!    at exact instruction starts and logical addresses, without guessing
//!    instruction lengths, mirror aliases or active pages. Multiple traces
//!    with different pages or source locations at the same PC are omitted.
//!
//! References
//!
//! - [1] `SjASMPlus` 1.24.1 manual, command line and SLD File Format version 1:
//!   <https://z00m128.github.io/sjasmplus/documentation.html#s_sld_file_format>
//! - [2] JNEXT Developer Guide §3.9.5.4.3, The z88dk map:
//!   <https://www.jnext.es/developer-guide/03-subsystems/09-5-source-level-debugging/04-3-z88dk-map.html>
//! - [3] `TopEmu` Mega Drive bus model: crates/top-core/src/md/debugger.rs:55,
//!   crates/top-core/src/md/effects.rs:352,386.
use super::{SourceLines, TextSymbol, source::MAX_ROWS};
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};

pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_FIELD: usize = 4096;
const MAX_SYMBOLS: usize = 65_536;
const RESIDENT_END: u32 = 0x1fff;
const MIRROR_END: u32 = 0x3fff;

#[derive(Clone, Copy)]
pub(super) enum Format {
    Sjasmplus,
    Z88dk,
}

pub(super) fn detect(text: &str) -> Option<Format> {
    let line = records(text).next()?.1;
    let (name, rest) = line.split_once(char::is_whitespace)?;
    if name.ends_with(':') && rest.split_whitespace().next() == Some("EQU") {
        Some(Format::Sjasmplus)
    } else if rest.trim_start().starts_with('=') {
        Some(Format::Z88dk)
    } else {
        None
    }
}

fn records(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().filter_map(|(i, line)| {
        let line = line.trim();
        (!line.is_empty() && !line.starts_with([';', '#'])).then_some((i + 1, line))
    })
}

pub(super) fn symbols(
    text: &str,
    format: Format,
    mut warn: impl FnMut(usize, &str),
) -> Result<Vec<TextSymbol<'_>>, String> {
    if text.len() > MAX_BYTES {
        return Err("symbol table exceeds the debugger's size limit".into());
    }
    let mut entries = Vec::new();
    for (row, (line_no, line)) in records(text).enumerate() {
        let error = |message| format!("line {line_no}: {message}");
        if row == MAX_SYMBOLS {
            return Err(error("too many symbol rows"));
        }
        let Some(entry) = (match format {
            Format::Sjasmplus => sjasmplus(line),
            Format::Z88dk => z88dk(line, |message| warn(line_no, message)),
        })
        .map_err(error)?
        else {
            continue;
        };
        entries.push(entry);
    }
    Ok(entries)
}

fn valid_field(field: &str) -> bool {
    !field.is_empty() && field.len() <= MAX_FIELD && !field.contains('\0')
}

fn hex(field: &str) -> Result<u64, &'static str> {
    if field.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        u64::from_str_radix(field, 16).map_err(|_| "invalid hexadecimal value")
    } else {
        Err("invalid hexadecimal value")
    }
}

fn sjasmplus(line: &str) -> Result<Option<TextSymbol<'_>>, &'static str> {
    let mut fields = line.split_whitespace();
    let name = fields
        .next()
        .and_then(|field| field.strip_suffix(':'))
        .ok_or("expected SjASMPlus label")?;
    if fields.next() != Some("EQU") {
        return Err("expected SjASMPlus EQU");
    }
    let address = hex(fields
        .next()
        .and_then(|value| value.strip_prefix("0x"))
        .ok_or("expected SjASMPlus hexadecimal value")?)?;
    if fields.next().is_some() {
        return Err("unexpected text after SjASMPlus value");
    }
    validate_fields(name, None)?;
    Ok(Some(TextSymbol {
        name,
        address: u32::try_from(address).map_err(|_| "invalid hexadecimal value")?,
        origin: None,
    }))
}

fn z88dk(line: &str, warn: impl FnOnce(&str)) -> Result<Option<TextSymbol<'_>>, &'static str> {
    let (binding, attributes) = line.split_once(';').ok_or("expected z88dk symbol type")?;
    let mut fields = attributes.splitn(6, ',').map(str::trim);
    let is_address = match fields.next() {
        Some("addr") => true,
        Some("const") => false,
        _ => {
            warn("unknown z88dk symbol type");
            return Ok(None);
        }
    };
    let (name, value) = binding
        .split_once('=')
        .ok_or("expected z88dk symbol assignment")?;
    let address = hex(value
        .trim()
        .strip_prefix('$')
        .ok_or("expected z88dk hexadecimal value")?)?;
    let origin = fields
        .nth(4)
        .filter(|path| !path.is_empty())
        .map(|location| {
            let (file, line) = location
                .rsplit_once(':')
                .ok_or("expected z88dk file:line")?;
            line.parse::<u32>()
                .map_err(|_| "invalid z88dk source line")?;
            Ok::<_, &str>(file)
        })
        .transpose()?;
    let name = name.trim();
    validate_fields(name, origin)?;
    if !is_address {
        return Ok(None);
    }
    Ok(Some(TextSymbol {
        name,
        address: u32::try_from(address).map_err(|_| "invalid hexadecimal value")?,
        origin,
    }))
}

fn validate_fields(name: &str, origin: Option<&str>) -> Result<(), &'static str> {
    if !valid_field(name)
        || name.contains(char::is_whitespace)
        || origin.is_some_and(|path| !valid_field(path))
    {
        return Err("invalid or oversized symbol name or source path");
    }
    Ok(())
}

pub(super) fn outside_resident_ram(address: u32) -> Option<&'static str> {
    match address {
        0..=RESIDENT_END => None,
        0x2000..=MIRROR_END => Some("Z80 RAM mirror"),
        0x8000..=0xffff => Some("Z80 bank window (current bank)"),
        0x4000..=0x7fff => Some("outside Z80 RAM"),
        _ => Some("outside the 16-bit Z80 address space"),
    }
}

pub(super) fn sld(text: &str) -> Result<(SourceLines, bool), String> {
    if text.len() > MAX_BYTES {
        return Err("SLD file exceeds the debugger's size limit".into());
    }
    let mut records = text.lines().enumerate();
    if records.next().map(|(_, line)| line) != Some("|SLD.data.version|1") {
        return Err("expected SjASMPlus SLD version 1".into());
    }
    let mut traces = BTreeMap::new();
    let mut omitted = false;
    for (index, record) in records {
        let error = |message| format!("line {}: {message}", index + 1);
        if index > MAX_ROWS {
            return Err(error("too many SLD records"));
        }
        if record.trim().is_empty() || record.starts_with("||") {
            continue;
        }
        let mut fields = record.splitn(8, '|');
        let [
            Some(file),
            Some(line),
            Some(_),
            Some(_),
            Some(page),
            Some(pc),
            Some(kind),
            Some(_),
        ] = core::array::from_fn(|_| fields.next())
        else {
            return Err(error("incomplete SLD record"));
        };
        if kind != "T" {
            continue;
        }
        let line = line
            .split(':')
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|&n| n != 0)
            .ok_or_else(|| error("invalid SLD source line"))?;
        let pc = pc
            .parse::<u16>()
            .map(u32::from)
            .map_err(|_| error("invalid SLD address"))?;
        let page = page
            .parse::<u16>()
            .map_err(|_| error("invalid SLD trace page"))?;
        if !valid_field(file) {
            return Err(error("invalid or oversized source path"));
        }
        if pc > MIRROR_END {
            omitted = true;
            continue;
        }
        let position = Some((page, file, line));
        let stored = traces.entry(pc).or_insert(position);
        if *stored != position {
            *stored = None;
            omitted = true;
        }
    }
    let mut lines = SourceLines::z80();
    for (pc, trace) in traces {
        if let Some((_, file, line)) = trace {
            lines.add_listing_row(file, line, pc, 1)?;
        }
    }
    Ok((lines, omitted))
}
