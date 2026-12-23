// SPDX-License-Identifier: MPL-2.0
//! Game Boy debugger projections for cartridge symbols and C source lines.

use alloc::{format, string::String, vec::Vec};

use top_core::{
    System,
    gb::{Gb, GbBankedAddress, GbDebugExt, GbMemoryRegion},
};
use top_host_api::{ListingLine, SourceRow, SourceView};
use top_probe::gb_symbols::{GbSymbolAddress, GbSymbols, SourceLocation};

use super::gb::{GbBankedRule, gb_listing};

const CONTEXT_LINES: u32 = 6;
const MAX_LISTING_ROWS: usize = 8;
const MAX_DISPLAY_CHARS: usize = 512;

pub(super) const fn symbol_address(banked: GbBankedAddress) -> Option<GbSymbolAddress> {
    match banked.region {
        GbMemoryRegion::Boot => None,
        _ => Some(GbSymbolAddress::new(banked.bank, banked.addr)),
    }
}

fn resolve(symbols: &GbSymbols, address: GbSymbolAddress) -> Option<(String, u32)> {
    let (name, offset) = symbols.resolve(address)?;
    Some((format!("{:02X}:{name}", address.bank), u32::from(offset)))
}

pub(crate) fn label_rule(system: &System<Gb>, label: GbSymbolAddress) -> GbBankedRule {
    let region = match system.gb_banked_address(label.addr).region {
        GbMemoryRegion::Boot => GbMemoryRegion::Rom0,
        region => region,
    };
    GbBankedRule::exec_banked(label.bank, label.addr).with_region(region)
}

pub(super) fn label(symbols: &GbSymbols, banked: GbBankedAddress) -> Option<(String, u32)> {
    resolve(symbols, symbol_address(banked)?)
}

pub(super) fn source_origin(
    symbols: &GbSymbols,
    banked: GbBankedAddress,
) -> Option<GbSymbolAddress> {
    let address = symbol_address(banked)?;
    symbols.source().line_for(address)?;
    Some(address)
}

pub(super) fn keep_stepping(
    symbols: &GbSymbols,
    origin: GbSymbolAddress,
    next: GbBankedAddress,
) -> bool {
    let source = symbols.source();
    source.line_for(origin).is_some_and(|start| {
        symbol_address(next)
            .and_then(|next| source.line_for(next))
            .is_none_or(|current| current == start)
    })
}

pub(crate) fn bus_symbol(
    system: &System<Gb>,
    symbols: &GbSymbols,
    pc: u16,
    bank: Option<u16>,
) -> Option<(String, u32)> {
    let address = match bank {
        Some(bank) => GbSymbolAddress::new(bank, pc),
        None => symbol_address(system.gb_banked_address(pc))?,
    };
    resolve(symbols, address)
}

pub(crate) fn source_view(
    system: &System<Gb>,
    symbols: &GbSymbols,
    pc: u16,
    interleaved: bool,
) -> Option<SourceView> {
    let table = symbols.source();
    if !table.has_data() {
        return None;
    }
    let Some(location) =
        symbol_address(system.gb_banked_address(pc)).and_then(|address| table.line_for(address))
    else {
        return Some(SourceView::Unavailable(String::from(
            "No source line for the current instruction.",
        )));
    };
    let first = location.line.saturating_sub(CONTEXT_LINES).max(1);
    let last = location.line.saturating_add(CONTEXT_LINES);
    let mut lines: Vec<_> = (first..=last)
        .zip(
            table
                .text(location.file)
                .unwrap_or_default()
                .lines()
                .skip(usize::try_from(first - 1).unwrap_or(usize::MAX)),
        )
        .map(|(line, text)| SourceRow {
            line,
            text: display_text(text),
            can_break: false,
            listing: Vec::new(),
            listing_truncated: false,
        })
        .collect();
    if interleaved {
        add_listings(system, symbols, location.file, &mut lines);
    }
    let diagnostic = match table.text(location.file) {
        None => Some(format!("Source file unavailable: {}", location.file)),
        Some(_) if lines.iter().all(|row| row.line != location.line) => {
            Some(format!("Source file has no line {}.", location.line))
        }
        Some(_) => None,
    };
    Some(SourceView::Excerpt {
        file: String::from(location.file),
        current_line: location.line,
        lines,
        diagnostic,
    })
}

fn display_text(text: &str) -> String {
    let mut chars = text.chars();
    let mut shown: String = chars.by_ref().take(MAX_DISPLAY_CHARS).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    shown
}

fn add_listings(system: &System<Gb>, symbols: &GbSymbols, file: &str, lines: &mut [SourceRow]) {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return;
    };
    for (address, len, line) in symbols.source().ranges(file, first.line..=last.line) {
        if symbol_address(system.gb_banked_address(address.addr)) != Some(address) {
            continue;
        }
        let Some(row) = lines.iter_mut().find(|row| row.line == line) else {
            continue;
        };
        let budget = MAX_LISTING_ROWS.saturating_sub(row.listing.len());
        let target = SourceLocation { file, line };
        let end = u32::from(address.addr) + u32::from(len);
        let mut listing = gb_listing(system, symbols, address.addr, budget + 1)
            .into_iter()
            .take_while(|instruction| {
                instruction.pc >= u32::from(address.addr)
                    && instruction.pc < end
                    && listing_line(symbols, address.bank, instruction) == Some(target)
            });
        row.listing.extend(listing.by_ref().take(budget));
        row.listing_truncated |= listing.next().is_some();
    }
}

fn listing_line<'a>(
    symbols: &'a GbSymbols,
    bank: u16,
    instruction: &ListingLine,
) -> Option<SourceLocation<'a>> {
    let addr = u16::try_from(instruction.pc).ok()?;
    symbols.source().line_for(GbSymbolAddress::new(bank, addr))
}
