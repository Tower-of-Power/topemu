// SPDX-License-Identifier: MPL-2.0
//! Mesen MLB and FCEUX `NameList`s. See the parent module for format references.

use super::{MAX_SYMBOLS, NesLocation, NesSymbol, bounded};
use alloc::{format, string::String, sync::Arc, vec::Vec};

const FCEUX_PAGE: u32 = 0x4000;

fn hex(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim().trim_start_matches('$'), 16).ok()
}

fn mlb_location(space: &str, offset: u32) -> Option<NesLocation> {
    Some(match space {
        "G" | "NesMemory" => NesLocation::Cpu(u16::try_from(offset).ok()?),
        "R" | "NesInternalRam" if offset < 0x800 => {
            NesLocation::InternalRam(u16::try_from(offset).ok()?)
        }
        "P" | "NesPrgRom" => NesLocation::PrgRom(offset),
        "W" | "NesWorkRam" => NesLocation::WorkRam(offset),
        "S" | "NesSaveRam" => NesLocation::SaveRam(offset),
        _ => return None,
    })
}

pub(super) fn mlb(file: &str, text: &str) -> Result<Vec<NesSymbol>, String> {
    let mut entries = Vec::new();
    for (index, row) in bounded(text)?.lines().enumerate() {
        let row = row.trim();
        if row.is_empty() || row.starts_with(['#', ';']) {
            continue;
        }
        let mut fields = row.splitn(4, ':');
        let Some((space, offsets, name)) = fields
            .next()
            .zip(fields.next())
            .zip(fields.next())
            .map(|((space, offsets), name)| (space, offsets, name))
        else {
            return Err(format!("line {}: expected space:address:name", index + 1));
        };
        // Mesen 2 may export other memory types in the same file.
        if mlb_location(space, 0).is_none() {
            continue;
        }
        let (first, last) = offsets.split_once('-').unwrap_or((offsets, offsets));
        let (Some(first), Some(last)) = (hex(first), hex(last)) else {
            return Err(format!("line {}: invalid MLB address", index + 1));
        };
        let len = last
            .checked_sub(first)
            .and_then(|delta| delta.checked_add(1));
        let (Some(location), Some(len), Some(_)) =
            (mlb_location(space, first), len, mlb_location(space, last))
        else {
            return Err(format!(
                "line {}: MLB range outside its address space",
                index + 1
            ));
        };
        let comment = fields.next().unwrap_or_default().replace("\\n", "\n");
        if !name.is_empty() || !comment.is_empty() {
            push(
                &mut entries,
                NesSymbol::new(location, name, &comment, file, len),
            )?;
        }
    }
    Ok(entries)
}

pub(super) fn nl(file: &str, text: &str, bank: Option<u32>) -> Result<Vec<NesSymbol>, String> {
    let mut entries = Vec::new();
    let mut pending = None;
    for (index, line) in bounded(text)?.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(continuation) = line.strip_prefix('\\') {
            let Some((_, _, comment)) = pending.as_mut() else {
                return Err(format!(
                    "line {}: comment has no preceding NL record",
                    index + 1
                ));
            };
            append_comment(comment, continuation);
            continue;
        }
        if let Some(row) = pending.take() {
            emit_nl(&mut entries, file, bank, row)?;
        }
        let mut fields = line.splitn(3, '#');
        let Some((addr_len, name, comment)) = fields
            .next()
            .zip(fields.next())
            .zip(fields.next())
            .map(|((addr_len, name), comment)| (addr_len, name, comment))
        else {
            return Err(format!(
                "line {}: expected $address#name#comment",
                index + 1
            ));
        };
        pending = Some((addr_len, name, String::from(comment)));
    }
    if let Some(row) = pending {
        emit_nl(&mut entries, file, bank, row)?;
    }
    Ok(entries)
}

fn append_comment(comment: &mut String, continuation: &str) {
    if !comment.is_empty() {
        comment.push('\n');
    }
    comment.push_str(continuation);
}

fn emit_nl(
    entries: &mut Vec<NesSymbol>,
    file: &str,
    bank: Option<u32>,
    (addr_len, name, comment): (&str, &str, String),
) -> Result<(), String> {
    let (address, count) = addr_len.split_once('/').unwrap_or((addr_len, "1"));
    let Some(address) = address.strip_prefix('$').and_then(hex) else {
        return Err(format!("invalid NL address in {addr_len}"));
    };
    let count = hex(count)
        .filter(|&count| count != 0)
        .ok_or("invalid NL array length")?;
    let last = address
        .checked_add(count - 1)
        .ok_or("NL array overflows address space")?;
    let start = match bank {
        Some(bank)
            if address >= 0x8000 && last <= 0xffff && address / FCEUX_PAGE == last / FCEUX_PAGE =>
        {
            let offset = bank.checked_mul(FCEUX_PAGE).ok_or("NL bank out of range")?;
            offset
                .checked_add(address % FCEUX_PAGE)
                .ok_or("NL bank out of range")?
        }
        None if last < 0x8000 => address,
        _ => {
            return Err(format!(
                "NL record {addr_len} outside its bank or RAM window"
            ));
        }
    };
    if name.is_empty() && comment.is_empty() {
        return Ok(());
    }
    let comment: Option<Arc<str>> = (!comment.is_empty()).then(|| Arc::from(comment));
    for delta in 0..count {
        let offset = start + delta;
        let location = if bank.is_some() {
            NesLocation::PrgRom(offset)
        } else {
            NesLocation::Cpu(u16::try_from(offset).map_err(|_| "NL RAM address out of range")?)
        };
        let indexed = (count != 1 && !name.is_empty()).then(|| format!("{name}[{delta:X}]"));
        let mut symbol = NesSymbol::new(location, indexed.as_deref().unwrap_or(name), "", file, 1);
        symbol.comment.clone_from(&comment);
        push(entries, symbol)?;
    }
    Ok(())
}

pub(super) fn push(entries: &mut Vec<NesSymbol>, symbol: NesSymbol) -> Result<(), String> {
    if entries.len() == MAX_SYMBOLS {
        return Err("too many NES symbols".into());
    }
    entries.push(symbol);
    Ok(())
}
