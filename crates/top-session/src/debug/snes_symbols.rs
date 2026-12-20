// SPDX-License-Identifier: MPL-2.0
//! Opt-in SNES symbol and source-line integration for [`SnesDebugSession`].
//!
//! Symbols and source maps are host-only metadata that never attach observers or
//! alter emulation. `S-CPU` (24-bit) and `SPC700` (16-bit `ARAM`) namespaces stay
//! strictly separated across symbol lookup, listing annotation, source views,
//! and label breakpoints.

use super::snes::SnesDebugSession;
use alloc::{format, string::String, vec::Vec};
use core::ops::Range;
use top_host_api::{
    AddressSpace, DebugError, ListingLine, Probe, Rule, RuleId, RuleSelector, SourceId, SourceRow,
    SourceView,
    snes::{ARAM, CPU, LOGICAL, ROM, SMP, SMP_LOGICAL, WRAM},
};
use top_probe::snes_symbols::{
    ImportError, ImportReport, SnesCpu, SnesSymbols, SourceResolver, SymbolDiagnostic,
};

const CONTEXT_LINES: u32 = 6;
const MAX_DISPLAY_CHARS: usize = 512;
const MAX_LISTING_ROWS: usize = 8;

impl SnesDebugSession {
    /// Read-only view of the session's SNES symbol and source-line tables.
    #[must_use]
    pub const fn symbols(&self) -> &SnesSymbols {
        &self.symbols
    }

    /// Mutable access to the session's SNES symbol and source-line tables.
    pub fn symbols_mut(&mut self) -> &mut SnesSymbols {
        &mut self.symbols
    }

    /// Replace the session's SNES symbol and source-line tables.
    pub fn set_symbols(&mut self, symbols: SnesSymbols) {
        self.symbols = symbols;
    }

    /// Import a `WLA-DX` `.sym` file into the `S-CPU` symbol table.
    ///
    /// # Errors
    /// Returns [`ImportError`] when the input is oversized or unrecognized.
    pub fn add_wla_symbols(
        &mut self,
        origin: &str,
        text: &str,
    ) -> Result<ImportReport, ImportError> {
        self.symbols.add_wla(origin, text)
    }

    /// Import an `asar` `.sym` file (`WLA-DX` or `NO$SNS`) into the `S-CPU` table.
    ///
    /// # Errors
    /// Returns [`ImportError`] when the input is oversized or unrecognized.
    pub fn add_asar_symbols(
        &mut self,
        origin: &str,
        text: &str,
    ) -> Result<ImportReport, ImportError> {
        self.symbols.add_asar(origin, text)
    }

    /// Import an `ld65` version-2 `.dbg` file into the `S-CPU` table.
    ///
    /// # Errors
    /// Returns [`ImportError`] when the input is oversized, lacks version 2, or
    /// exceeds debugger limits.
    pub fn add_ld65_debug(
        &mut self,
        origin: &str,
        text: &str,
    ) -> Result<ImportReport, ImportError> {
        self.symbols.add_ld65(origin, text)
    }

    /// Import a linked Calypsi 65816 `ELF`/`DWARF` binary into the `S-CPU` table.
    ///
    /// # Errors
    /// Returns [`ImportError`] when the buffer is not a linked `EM_65816` executable.
    pub fn add_calypsi_elf(
        &mut self,
        origin: &str,
        bytes: &[u8],
    ) -> Result<ImportReport, ImportError> {
        self.symbols.add_calypsi_elf(origin, bytes)
    }

    /// Import `SPC700` (`ARAM`) symbols and optional source lines into [`SnesCpu::Spc700`].
    ///
    /// # Errors
    /// Returns [`ImportError`] when the input is oversized or unrecognized.
    pub fn add_spc700_symbols(
        &mut self,
        origin: &str,
        text: &str,
    ) -> Result<ImportReport, ImportError> {
        self.symbols.add_spc700(origin, text)
    }

    /// Resolve referenced source files across both `S-CPU` and `SPC700` through
    /// `resolver`, returning structured missing-source diagnostics without failing.
    #[must_use]
    pub fn load_symbol_sources(
        &mut self,
        resolver: &mut dyn SourceResolver,
    ) -> Vec<SymbolDiagnostic> {
        self.symbols.load_sources(resolver)
    }

    pub(super) fn resolve_symbol(&self, master: SourceId, pc: u32) -> Option<(String, u32)> {
        let cpu = source_to_cpu(master)?;
        self.symbols
            .resolve(cpu, pc)
            .map(|(name, offset)| (String::from(name), offset))
    }

    pub(super) fn resolve_space_symbol(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Option<(String, u32)> {
        match space {
            LOGICAL => {
                let pc = u32::try_from(offset).ok()?;
                self.symbols
                    .resolve(SnesCpu::Scpu, pc)
                    .map(|(name, dist)| (String::from(name), dist))
            }
            SMP_LOGICAL | ARAM => {
                let pc = u32::try_from(offset).ok()?;
                self.symbols
                    .resolve(SnesCpu::Spc700, pc)
                    .map(|(name, dist)| (String::from(name), dist))
            }
            WRAM => {
                let rel = u32::try_from(offset).ok()?;
                if rel >= 0x2_0000 {
                    return None;
                }
                self.symbols
                    .resolve(SnesCpu::Scpu, 0x7e_0000 + rel)
                    .map(|(name, dist)| (String::from(name), dist))
            }
            ROM => {
                let rom_off = u32::try_from(offset).ok()?;
                self.symbols
                    .resolve_rom_offset(rom_off)
                    .map(|(name, dist)| (String::from(name), dist))
            }
            _ => None,
        }
    }

    pub(super) fn snes_source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        let cpu = source_to_cpu(master)?;
        let table = self.symbols.source(cpu);
        if !table.has_data() {
            return None;
        }
        let Some(location) = pc.and_then(|addr| table.line_for(addr)) else {
            return Some(SourceView::Unavailable(String::from(
                "No source line for the current instruction.",
            )));
        };
        let mut lines = Vec::new();
        let diagnostic = match table.text(location.file) {
            Some(Ok(text)) => {
                let first = location.line.saturating_sub(CONTEXT_LINES).max(1);
                let last = location.line.saturating_add(CONTEXT_LINES);
                let skip = usize::try_from(first - 1).unwrap_or(0);
                for (line, line_text) in (first..=last).zip(text.lines().skip(skip)) {
                    let code = table.code_at_or_after(location.file, line);
                    let mut row = SourceRow {
                        line,
                        text: display_text(line_text),
                        can_break: code.is_some(),
                        listing: Vec::new(),
                        listing_truncated: false,
                    };
                    if interleaved
                        && let Some((actual, ranges)) = code
                        && actual == line
                    {
                        (row.listing, row.listing_truncated) =
                            interleaved_listing(self, master, ranges);
                    }
                    lines.push(row);
                }
                if lines.iter().any(|row| row.line == location.line) {
                    None
                } else {
                    Some(format!("Source file has no line {}.", location.line))
                }
            }
            Some(Err(reason)) => Some(String::from(reason)),
            None => Some(format!("Source file unavailable: {}", location.file)),
        };
        Some(SourceView::Excerpt {
            file: String::from(location.file),
            current_line: location.line,
            lines,
            diagnostic,
        })
    }

    pub(super) fn snes_break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let (cpu, pc) = self
            .symbols
            .lookup_qualified(name)
            .ok_or(DebugError::InvalidTarget)?;
        let source = match cpu {
            SnesCpu::Scpu => CPU,
            SnesCpu::Spc700 => SMP,
        };
        self.set_rule(Rule {
            source,
            selector: RuleSelector::Instruction { pc },
        })
    }
}

const fn source_to_cpu(master: SourceId) -> Option<SnesCpu> {
    match master {
        CPU => Some(SnesCpu::Scpu),
        SMP => Some(SnesCpu::Spc700),
        _ => None,
    }
}

fn display_text(text: &str) -> String {
    let mut chars = text.chars();
    let mut shown: String = chars.by_ref().take(MAX_DISPLAY_CHARS).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    shown
}

fn interleaved_listing(
    session: &SnesDebugSession,
    master: SourceId,
    ranges: &[Range<u32>],
) -> (Vec<ListingLine>, bool) {
    let mut listing = Vec::new();
    for range in ranges.iter().take(MAX_LISTING_ROWS) {
        let budget = MAX_LISTING_ROWS - listing.len();
        let end = range.end.max(range.start.saturating_add(1));
        let Ok(rows) = session.listing(master, range.start, budget + 1) else {
            continue;
        };
        let mut rows = rows
            .into_iter()
            .take_while(|row| (range.start..end).contains(&row.pc));
        listing.extend(rows.by_ref().take(budget));
        if rows.next().is_some() {
            return (listing, true);
        }
    }
    (listing, ranges.len() > MAX_LISTING_ROWS)
}
