// SPDX-License-Identifier: MPL-2.0
//! asm6 and NESASM text listings.
//!
//! asm6 prints a five-digit PC followed by individual hex bytes and source
//! columns. Its reported source coordinates refer to the listing itself.
//! NESASM prefixes a decimal source line and a hex bank:address pair. File
//! markers (for example `#[1] program.asm`) change the source path. An 8 KiB
//! bank number is a physical PRG offset when the address is in the CPU PRG
//! window and the bank fits the cartridge. Bytes omitted by listing options
//! and unnumbered continuation rows yield no distinct source mapping.
//!
//! Column evidence: public asm6 v1.6 and NESASM 3.01 output examples (observed)
//! and the NESASM user's guide (documented).
//! - <https://forums.nesdev.org/viewtopic.php?p=233803>
//! - <https://forums.nesdev.org/viewtopic.php?p=58139>
//! - <https://github.com/camsaul/nesasm/blob/master/usage.txt>

use super::{NesLocation, NesSymbol, PRG_SOURCE_BASE, SourceLines, bounded, labels};
use alloc::{format, string::String, vec::Vec};

const NESASM_PAGE: u32 = 0x2000;

struct Row<'a> {
    pc: u16,
    bank: Option<u32>,
    line: u32,
    len: u32,
    source: &'a str,
}

fn hex(field: &str, digits: usize) -> Option<u32> {
    if field.len() != digits || !field.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(field, 16).ok()
}

fn word(text: &str) -> (&str, &str) {
    text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()))
}

fn asm6(row: &str, line: u32) -> Option<Row<'_>> {
    let (address, rest) = word(row);
    let pc = u16::try_from(hex(address, 5)?).ok()?;
    let (len, source) = columns(rest, false);
    Some(Row {
        pc,
        bank: None,
        line,
        len,
        source,
    })
}

fn nesasm(row: &str) -> Option<Row<'_>> {
    let (line, rest) = word(row.trim_start());
    let line = line.parse().ok()?;
    let (place, rest) = word(rest.trim_start());
    let (bank, address) = place.split_once(':')?;
    let bank = hex(bank, 2)?;
    let pc = u16::try_from(hex(address, 4)?).ok()?;
    let (len, source) = columns(rest, true);
    Some(Row {
        pc,
        bank: Some(bank),
        line,
        len,
        source,
    })
}

fn columns(rest: &str, grouped: bool) -> (u32, &str) {
    let mut tail = rest.strip_prefix(' ').unwrap_or(rest);
    let mut count = 0;
    while !tail.starts_with(char::is_whitespace) {
        let (field, rest) = word(tail);
        if hex(field, 2).is_some() {
            count += 1;
        } else if grouped && hex(field, 4).is_some() {
            count += 2;
        } else {
            break;
        }
        tail = rest.strip_prefix(' ').unwrap_or(rest);
    }
    (count, tail.trim_start())
}

fn source_marker(row: &str) -> Option<&str> {
    let (depth, path) = row.trim_start().strip_prefix("#[")?.split_once(']')?;
    depth.parse::<u32>().ok()?;
    let path = path.trim();
    (!path.is_empty()).then_some(path)
}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || b"_@.".contains(&first))
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"_@.".contains(&byte))
}

fn mnemonic(word: &str) -> bool {
    (0..=u8::MAX).any(|opcode| crate::mos6502::opcode(opcode).0.eq_ignore_ascii_case(word))
}

fn label(source: &str, is_nesasm: bool) -> Option<&str> {
    let (first, rest) = word(source.split(';').next()?.trim_end());
    if let Some(name) = first.strip_suffix(':') {
        return valid_name(name).then_some(name);
    }
    // A bare identifier followed by a mnemonic is a label, as is a lone
    // non-mnemonic identifier. Keep assembler directives and equates out.
    let (next, _) = word(rest.trim_start());
    let directive = first.starts_with('.') && !is_nesasm
        || [
            "bank", "org", "base", "list", "nolist", "mlist", "nomlist", "endm", "code", "data",
            "bss", "zp", "endif", "endr", "else", "rs", "inesprg", "ineschr", "inesmap", "inesmir",
        ]
        .iter()
        .any(|key| key.eq_ignore_ascii_case(first.trim_start_matches('.')));
    (valid_name(first) && !directive && !mnemonic(first) && (next.is_empty() || mnemonic(next)))
        .then_some(first)
}

fn location(row: &Row<'_>, prg_len: u32) -> Option<(NesLocation, u32)> {
    let addr = u32::from(row.pc);
    if let Some(bank) = row.bank {
        if row.pc >= 0x8000 {
            let offset = bank * NESASM_PAGE + addr % NESASM_PAGE;
            let len = prg_len
                .checked_sub(offset)?
                .min(NESASM_PAGE - addr % NESASM_PAGE);
            return (len != 0).then_some((NesLocation::PrgRom(offset), len));
        }
        // CHR banks in NESASM can have addresses below the CPU PRG window.
        // Leave those rows out as they cannot be identified as CPU code.
        return None;
    }
    Some((NesLocation::Cpu(row.pc), PRG_SOURCE_BASE - addr))
}

pub(super) fn parse(
    file: &str,
    text: &str,
    prg_len: u32,
) -> Result<(Vec<NesSymbol>, SourceLines), String> {
    let text = bounded(text)?;
    let mut entries = Vec::new();
    let mut lines = SourceLines::linear();
    let mut source_file = file;
    let mut global = "";
    let mut matched = false;
    for (index, record) in text.lines().enumerate() {
        if let Some(path) = source_marker(record) {
            source_file = path;
            continue;
        }
        let number = u32::try_from(index + 1).map_err(|_| "too many listing lines")?;
        let Some(row) = nesasm(record).or_else(|| asm6(record, number)) else {
            continue;
        };
        matched = true;
        let is_nesasm = row.bank.is_some();
        let Some((location, available)) = location(&row, prg_len) else {
            continue;
        };
        if let Some(name) = label(row.source, is_nesasm) {
            let name = if name.starts_with(['@', '.']) {
                format!("{global}{name}")
            } else {
                global = name;
                String::from(name)
            };
            labels::push(&mut entries, NesSymbol::new(location, &name, "", file, 1))?;
        }
        if row.len == 0 {
            continue;
        }
        if let Some(address) = location.source_coordinate() {
            let (path, line) = if is_nesasm && source_file != file {
                (source_file, row.line)
            } else {
                (file, number)
            };
            lines.add_listing_row(path, line, address, row.len.min(available))?;
        }
    }
    if !matched {
        return Err("not an asm6 or NESASM listing".into());
    }
    lines.set_text(file, text);
    Ok((entries, lines))
}
