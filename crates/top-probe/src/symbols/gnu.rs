// SPDX-License-Identifier: MPL-2.0
//! Strict subsets of GNU nm (BSD output) and the linked part of GNU ld maps.
//! Addresses are logical VMAs. An LMA describes the bytes before installation
//! and cannot establish the debugger's physical mapping.

use core::ops::Range;

pub(super) struct Row<'a> {
    pub address: u64,
    pub name: &'a str,
    pub source: Option<(&'a str, u32)>,
}

pub(super) fn hex(value: &str) -> Result<u64, &'static str> {
    let digits = value.strip_prefix("0x").unwrap_or(value);
    if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid hex address");
    }
    u64::from_str_radix(digits, 16).map_err(|_| "invalid hex address")
}

pub(super) fn nm(line: &str) -> Result<Row<'_>, &'static str> {
    let mut fields = line.split_ascii_whitespace();
    let address = hex(fields.next().ok_or("missing address")?)?;
    // Only defined symbols with a linked value. In particular U, w and v
    // are undefined and a common symbol's value can be its size.
    let kind = fields.next().ok_or("missing nm symbol type")?;
    if kind.len() != 1 || !"AaBbDdGgRrSsTtVW".contains(kind) {
        return Err("unsupported nm symbol type");
    }
    let name = fields.next().ok_or("missing name")?;
    let source = if let Some(position) = fields.next() {
        let (file, number) = position.rsplit_once(':').ok_or("expected file:line")?;
        if file.is_empty() || !number.bytes().all(|c| c.is_ascii_digit()) {
            return Err("invalid file:line");
        }
        let number = number
            .parse::<u32>()
            .ok()
            .filter(|n| *n != 0)
            .ok_or("invalid line number")?;
        Some((file, number))
    } else {
        None
    };
    if fields.next().is_some() {
        return Err("unexpected text after nm symbol");
    }
    Ok(Row {
        address,
        name,
        source,
    })
}

#[derive(Default)]
pub(super) struct LinkMap {
    header: bool,
    section: Option<Range<u64>>,
}

fn linked(value: &str) -> Result<u64, &'static str> {
    if !value.starts_with("0x") {
        return Err("expected linked hex value");
    }
    hex(value)
}

impl LinkMap {
    pub(super) fn parse<'a>(
        &mut self,
        line: &'a str,
        window: &Range<u64>,
    ) -> Result<Option<Row<'a>>, &'static str> {
        if line == "Linker script and memory map" && !self.header && self.section.is_none() {
            self.header = true;
            return Ok(None);
        }
        let mut fields = line.split_ascii_whitespace();
        let first = fields.next().ok_or("missing section or address")?;
        if first.starts_with('.') && super::qualified::valid_name(first) {
            let start = linked(fields.next().ok_or("missing section address")?)?;
            let size = linked(fields.next().ok_or("missing section size")?)?;
            let end = start.checked_add(size).ok_or("section wraps")?;
            if size == 0 || !window.contains(&start) || end > window.end {
                return Err("section outside mapping");
            }
            if let Some(word) = fields.next() {
                if word != "load" || fields.next() != Some("address") {
                    return Err("unsupported section suffix");
                }
                let load = linked(fields.next().ok_or("missing load address")?)?;
                load.checked_add(size).ok_or("load image wraps")?;
                if fields.next().is_some() {
                    return Err("unexpected text after load address");
                }
            }
            self.section = Some(start..end);
            return Ok(None);
        }
        let address = linked(first)?;
        if !self
            .section
            .as_ref()
            .is_some_and(|range| range.contains(&address))
        {
            return Err("symbol outside linked section");
        }
        let name = fields.next().ok_or("missing name")?;
        if fields.next().is_some() {
            return Err("unsupported ld expression");
        }
        Ok(Some(Row {
            address,
            name,
            source: None,
        }))
    }
}
