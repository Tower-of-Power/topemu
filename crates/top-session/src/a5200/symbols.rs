// SPDX-License-Identifier: MPL-2.0
//! Names and source lines in an Atari 5200 session: what the debugger shows and
//! binds breakpoints to. Display only; nothing here reaches the machine.
//!
//! The tables are `top_probe::a5200` (its header lists the formats). A host reads
//! the sidecar files, hands them to [`A5200Session::load_symbol_files`] and then
//! gives the text of each source file the table names to
//! [`A5200Session::set_source_text`].
//!
//! # Banks
//!
//! 1. A lookup at an address asks with the payload offset the cartridge maps
//!    there now, and with the mapped bank as the assembler bank (U-1958).
//! 2. A name in a banked cartridge is shown as `BB:name`, `BB` the mapped bank
//!    in hexadecimal.
//! 3. A label breakpoint takes `name`, `BB:name` or, with no such name,
//!    `BB:AAAA`. A name that means two places needs the bank.
//! 4. A label or source-line breakpoint whose place has a payload offset stops
//!    only where that byte is mapped, at any mirror of it. A place without one
//!    (a fixed region repeated in every bank, a label table) stops at its bus
//!    address, in its bank when the sidecar gave one and the cartridge switches.
//! 5. Replacing the table ends a source step and drops the label and
//!    source-line breakpoints, which were bound to it.

use alloc::{format, string::String, sync::Arc, vec::Vec};
use top_core::a5200::prelude::*;
use top_host_api::{
    DebugError, ListingLine, Probe, Rule, RuleId, RuleSelector, SourceRow, SourceView,
};
use top_probe::a5200::{A5200Symbols, Place};

use super::{
    A5200Session,
    debug::SALLY,
    rules::{ArmedRule, Code},
};
use crate::debug::source::display_text;

const CONTEXT_LINES: u32 = 6;
const MAX_LISTING_ROWS: usize = 8;

impl A5200Session {
    /// The names and source lines of the program, from its sidecars.
    #[must_use]
    pub fn symbols(&self) -> &A5200Symbols {
        &self.staging.symbols
    }

    /// Replace the program's names and source lines. A running machine is not
    /// affected.
    pub fn set_symbols(&mut self, symbols: A5200Symbols) {
        self.staging.symbols = Arc::new(symbols);
        self.drop_symbol_rules();
    }

    /// Import the sidecar files of the program, each by its content, and
    /// replace the table with them. Returns what the user should be told.
    pub fn load_symbol_files(&mut self, files: &[(&str, &[u8])]) -> Vec<String> {
        let mut symbols = A5200Symbols::default();
        let image_len = u32::try_from(self.system.a5200_rom_len()).unwrap_or(u32::MAX);
        let messages = symbols.import_files(files, image_len);
        self.set_symbols(symbols);
        messages
    }

    /// Record the text of one of [`A5200Symbols::files`], or why it could not
    /// be read.
    pub fn set_source_text(&mut self, file: &str, text: Result<String, String>) {
        Arc::make_mut(&mut self.staging.symbols).set_text(file, text);
    }

    /// The bank and payload offset the cartridge maps at `pc` now.
    fn mapped(&self, pc: u16) -> (u16, Option<u32>) {
        self.system.a5200_window(pc).map_or((0, None), |window| {
            (window.bank.into(), u32::try_from(window.offset).ok())
        })
    }

    /// Whether the cartridge switches banks.
    fn banked(&self) -> bool {
        self.system
            .a5200_window(0x4000)
            .is_some_and(|window| window.banks > 1)
    }

    /// Bytes of one switched bank: 32 KiB in a `SuperCart`, else the 4 KiB
    /// windows of Bounty Bob.
    fn bank_len(&self) -> u32 {
        let banks = self
            .system
            .a5200_window(0x4000)
            .map_or(1, |window| usize::from(window.banks));
        if self.system.a5200_rom_len() == banks * 0x8000 {
            0x8000
        } else {
            0x1000
        }
    }

    /// The bank whose selection maps the byte at payload offset `image`.
    fn bank_of(&self, image: u32) -> Option<u32> {
        let window = self.system.a5200_window(0x4000)?;
        let first = u32::try_from(window.offset).ok()?;
        let base = first.checked_sub(u32::from(window.bank) * self.bank_len())?;
        Some(image.checked_sub(base)? / self.bank_len() % u32::from(window.banks.max(1)))
    }

    /// The name at or below `pc` in the current mapping.
    pub(super) fn name_at(&self, pc: u16) -> Option<(String, u32)> {
        let (bank, image) = self.mapped(pc);
        self.named(pc, bank, image)
    }

    fn named(&self, pc: u16, bank: u16, image: Option<u32>) -> Option<(String, u32)> {
        let (name, offset) = self.staging.symbols.resolve(pc, bank, image)?;
        let switched = self
            .system
            .a5200_window(pc)
            .is_some_and(|window| window.banks > 1);
        let name = if switched {
            format!("{bank:02X}:{name}")
        } else {
            name.into()
        };
        Some((name, offset))
    }

    /// The name of an address in a cartridge bank a trace recorded.
    pub(super) fn name_in_bank(&self, pc: u16, bank: Option<u16>) -> Option<(String, u32)> {
        let Some((bank, window)) = bank.zip(self.system.a5200_window(pc)) else {
            return self.name_at(pc);
        };
        let offset = i64::try_from(window.offset).ok()?
            + (i64::from(bank) - i64::from(window.bank)) * i64::from(self.bank_len());
        self.named(pc, bank, u32::try_from(offset).ok())
    }

    pub(super) fn line_key(&self, pc: u16) -> Option<(usize, u32)> {
        let (bank, image) = self.mapped(pc);
        self.staging.symbols.line_key(pc, bank, image)
    }

    fn code(&self, place: Place) -> Code {
        Code {
            address: place.address,
            image: place.image,
            bank: u8::try_from(place.bank)
                .ok()
                .filter(|&bank| bank != 0 && place.image.is_none() && self.banked()),
        }
    }

    /// Where a `SourceLine` rule breaks. Rewrites its file to the recorded path
    /// and fills the line it bound to.
    pub(super) fn bind_source(&self, rule: &mut Rule) -> Result<Option<Vec<Code>>, DebugError> {
        let RuleSelector::SourceLine {
            file,
            line,
            bound_line,
        } = &mut rule.selector
        else {
            return Ok(None);
        };
        let table = &self.staging.symbols;
        let path = table.resolve_file(file).ok_or(DebugError::InvalidTarget)?;
        let (actual, places) = table
            .code_at_or_after(path, (*line).max(1))
            .filter(|_| *line != 0)
            .ok_or(DebugError::InvalidTarget)?;
        let code = places.iter().map(|&place| self.code(place)).collect();
        *file = path.into();
        *bound_line = Some(actual);
        Ok(Some(code))
    }

    /// The single place a label spelling means.
    fn label(&self, text: &str) -> Option<Code> {
        let table = &self.staging.symbols;
        let (bank, name) = match text.split_once(':') {
            Some((bank, name)) if table.places(text).next().is_none() => {
                (Some(u8::from_str_radix(bank, 16).ok()?), name)
            }
            _ => (None, text),
        };
        let mut found = table.places(name).filter(|place| {
            bank.is_none_or(|bank| {
                place.image.map_or(place.bank == u16::from(bank), |image| {
                    self.bank_of(image) == Some(u32::from(bank))
                })
            })
        });
        if let Some(first) = found.next() {
            let code = |place: Place| {
                let mut code = self.code(place);
                if let Some(bank) = bank
                    && code.image.is_none()
                    && self
                        .system
                        .a5200_window(code.address)
                        .is_some_and(|window| window.banks > 1)
                {
                    code.bank = Some(bank);
                }
                code
            };
            let first = code(first);
            return found.all(|place| code(place) == first).then_some(first);
        }
        // A bank-qualified address.
        let bank = bank.filter(|_| name.len() == 4 && table.places(name).next().is_none())?;
        let address = u16::from_str_radix(name, 16).ok()?;
        let window = self.system.a5200_window(address)?;
        (bank < window.banks).then_some(Code {
            address,
            image: None,
            bank: Some(bank),
        })
    }

    pub(super) fn break_at_name(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let code = self.label(name).ok_or(DebugError::InvalidTarget)?;
        self.admit_debug()?;
        let rule = ArmedRule::at(
            Rule {
                source: SALLY,
                selector: RuleSelector::Instruction {
                    pc: u32::from(code.address),
                },
            },
            alloc::vec![code],
        )?;
        Ok(self.arm(rule))
    }

    /// The source excerpt around `pc`.
    pub(super) fn source_excerpt(&self, pc: Option<u32>, interleaved: bool) -> Option<SourceView> {
        let table = &self.staging.symbols;
        if !table.has_lines() {
            return None;
        }
        let line = pc.and_then(|pc| u16::try_from(pc).ok()).and_then(|pc| {
            let (bank, image) = self.mapped(pc);
            table.line_for(pc, bank, image)
        });
        let Some((file, current)) = line else {
            return Some(SourceView::Unavailable(
                "No source line for the current instruction.".into(),
            ));
        };
        let mut lines = Vec::new();
        let diagnostic = match table.text(file) {
            Some(Ok(text)) => {
                let first = current.saturating_sub(CONTEXT_LINES).max(1);
                let last = current.saturating_add(CONTEXT_LINES);
                for (line, text) in (first..=last).zip(text.lines().skip((first - 1) as usize)) {
                    let places = table
                        .code_at_or_after(file, line)
                        .filter(|&(actual, _)| actual == line)
                        .map_or(&[][..], |(_, places)| places);
                    let mut row = SourceRow {
                        line,
                        text: display_text(text),
                        can_break: table.code_at_or_after(file, line).is_some(),
                        listing: Vec::new(),
                        listing_truncated: false,
                    };
                    if interleaved && !places.is_empty() {
                        (row.listing, row.listing_truncated) = self.line_listing(places);
                    }
                    lines.push(row);
                }
                if lines.iter().any(|row| row.line == current) {
                    None
                } else {
                    Some(format!("Source file has no line {current}."))
                }
            }
            Some(Err(message)) => Some(message.into()),
            None => Some(format!("Source file unavailable: {file}")),
        };
        Some(SourceView::Excerpt {
            file: file.into(),
            current_line: current,
            lines,
            diagnostic,
        })
    }

    /// The instructions a line produced. A row in a bank that is not mapped
    /// cannot be read now, so it is left out and the list is marked partial.
    fn line_listing(&self, places: &[Place]) -> (Vec<ListingLine>, bool) {
        let mut rows = Vec::new();
        let mut partial = places.len() > MAX_LISTING_ROWS;
        for place in places.iter().take(MAX_LISTING_ROWS) {
            if place
                .image
                .is_some_and(|image| self.mapped(place.address).1 != Some(image))
            {
                partial = true;
                continue;
            }
            if let Ok(mut row) = self.listing(SALLY, place.address.into(), 1) {
                rows.append(&mut row);
            }
        }
        (rows, partial)
    }
}
