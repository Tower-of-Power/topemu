// SPDX-License-Identifier: MPL-2.0
//! GBDK-2020 linked addresses from `ASxxxx` maps and `SDCC` debug sidecars.

use alloc::collections::BTreeMap;

use super::{
    GbSymbolAddress, ImportError, Labels, hex_u32, lines, push_label,
    source::{MAX_ROWS, RawRows},
};

fn address(value: &str, area_bank: Option<u16>) -> Option<GbSymbolAddress> {
    if let Some(address) = GbSymbolAddress::parse(value) {
        return Some(address);
    }
    let raw = hex_u32(value)?;
    let [bank_hi, bank_lo, addr_hi, addr_lo] = raw.to_be_bytes();
    let mut bank = u16::from_be_bytes([bank_hi, bank_lo]);
    let addr = u16::from_be_bytes([addr_hi, addr_lo]);
    if bank == 0 {
        // Unpaged addresses in the upper half of a 32 KiB ROM use bank 1.
        bank = area_bank.unwrap_or(u16::from((0x4000..0x8000).contains(&addr)));
    }
    (bank <= 0x1ff).then_some(GbSymbolAddress::new(bank, addr))
}

fn program_name(name: &str) -> bool {
    let area = name.strip_prefix("s_").or_else(|| name.strip_prefix("l_"));
    !name.starts_with('.')
        && !name.starts_with("___bank_")
        && !name.starts_with("b_")
        && !name.contains('$')
        && !area
            .is_some_and(|area| !area.is_empty() && !area.bytes().any(|b| b.is_ascii_lowercase()))
        && !name
            .rsplit_once('.')
            .is_some_and(|(_, line)| !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn noi(text: &str) -> Result<Labels<'_>, ImportError> {
    let mut labels = Labels::new();
    let mut recognized = false;
    for (line, row) in lines(text) {
        let mut fields = row.split_whitespace();
        match fields.next() {
            Some("DEF") => {
                let (Some(name), Some(value), None) = (fields.next(), fields.next(), fields.next())
                else {
                    return Err(ImportError::InvalidLine { line });
                };
                if program_name(name) {
                    if let Some(address) = address(value, None) {
                        push_label(&mut labels, address, name, line)?;
                    } else if hex_u32(value).is_none() {
                        return Err(ImportError::InvalidLine { line });
                    }
                }
                recognized = true;
            }
            Some("LOAD") => recognized = true,
            _ => {}
        }
    }
    recognized
        .then_some(labels)
        .ok_or(ImportError::UnsupportedFormat)
}

pub(super) fn recognizes_map(text: &str) -> bool {
    text.lines()
        .any(|row| row.trim_start().starts_with("ASxxxx Linker"))
}

fn map_label(row: &str, area_bank: Option<u16>) -> Option<(GbSymbolAddress, &str)> {
    let mut fields = row.split_whitespace();
    let first = fields.next()?;
    // The wide map may print a separate memory-space prefix before the value.
    let value = if first.len() == 2 && first.ends_with(':') {
        fields.next()?
    } else {
        first
    };
    let addr = address(value, area_bank)?;
    let name = fields.next()?;
    program_name(name).then_some((addr, name))
}

pub(super) fn map(text: &str) -> Result<Labels<'_>, ImportError> {
    let mut labels = Labels::new();
    let mut area_bank = None;
    let mut read_labels = false;
    for (line, row) in lines(text) {
        if row.starts_with("ASxxxx Linker") || row.starts_with("Area ") {
            read_labels = false;
            area_bank = None;
        } else if row.starts_with("Value ") && row.contains("Global") {
            read_labels = true;
        } else if !read_labels {
            if let Some((area, _)) = row.split_once('=') {
                area_bank = area
                    .split_whitespace()
                    .nth(1)
                    .and_then(hex_u32)
                    .filter(|value| *value > 0xffff)
                    .and_then(|value| u16::try_from(value >> 16).ok());
            }
        } else if !row.starts_with("-----") {
            for column in row.split('|') {
                if let Some((address, name)) = map_label(column, area_bank) {
                    push_label(&mut labels, address, name, line)?;
                }
            }
        }
    }
    Ok(labels)
}

pub(super) fn cdb(text: &str) -> Result<RawRows<'_>, ImportError> {
    let mut rows = BTreeMap::new();
    let mut recognized = false;
    for (line, row) in lines(text) {
        recognized |= matches!(row.as_bytes(), [b'M' | b'F' | b'S' | b'L' | b'T', b':', ..]);
        let Some(record) = row.strip_prefix("L:C$") else {
            continue;
        };
        let invalid = ImportError::InvalidLine { line };
        let (location, value) = record.rsplit_once(':').ok_or(invalid)?;
        let (file, position) = location.split_once('$').ok_or(invalid)?;
        let (number, _) = position.split_once('$').ok_or(invalid)?;
        let number = number.parse::<u32>().map_err(|_| invalid)?;
        let address = address(value, None).ok_or(invalid)?;
        if file.is_empty() {
            return Err(invalid);
        }
        if file.len() > super::source::MAX_PATH {
            return Err(ImportError::SizeLimit);
        }
        if number != 0 && address.addr < 0x8000 {
            rows.insert(address, (file, number));
            if rows.len() > MAX_ROWS {
                return Err(ImportError::SizeLimit);
            }
        }
    }
    recognized
        .then_some(rows)
        .ok_or(ImportError::UnsupportedFormat)
}
