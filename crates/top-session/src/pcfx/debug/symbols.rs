// SPDX-License-Identifier: MPL-2.0
//! The program's sidecar names and source lines, for the V810 debugger
//! (`docs/debug-symbols.md`, "PC-FX debugger symbols and source").
//!
//! They are host data: they stay out of the machine, its states, its movies and
//! its rewind history. The format rules live in `top_probe::symbols::v810`.

use alloc::{boxed::Box, string::String, vec::Vec};
use top_host_api::{
    AddressSpace, DebugError, Probe as _, Rule, RuleId, RuleSelector, SourceId, SourceView,
};
use top_probe::symbols::v810::{V810Symbols, canonical};

use crate::{debug::source, pcfx::PcfxSession};

use super::{PCFX_BIOS, PCFX_DRAM, PCFX_MEMORY, PCFX_V810, cpu};

/// Where the BIOS storage space sits on the bus, at its folded address.
const BIOS_BASE: u32 = 0xfff0_0000;

impl PcfxSession {
    /// Replace the program's names and source lines. Breakpoints set on a
    /// source line of the earlier table are removed.
    pub fn set_symbols(&mut self, symbols: V810Symbols) {
        if let Some(debug) = self.debug.as_deref_mut() {
            let lines: Vec<_> = debug
                .exec
                .obs
                .rules
                .iter()
                .filter(|(_, rule)| matches!(rule.rule.selector, RuleSelector::SourceLine { .. }))
                .map(|(&id, _)| id)
                .collect();
            for id in lines {
                debug.remove(id);
            }
        }
        self.symbols = Some(Box::new(symbols));
    }

    /// The names and source lines given by [`Self::set_symbols`].
    #[must_use]
    pub fn symbols(&self) -> Option<&V810Symbols> {
        self.symbols.as_deref()
    }

    /// The name at or below `pc` and the distance from it. Every V810 name the
    /// debugger shows comes from here.
    pub(super) fn name_at(&self, pc: u32) -> Option<(String, u32)> {
        let (name, offset) = self.symbols.as_deref()?.resolve(pc)?;
        Some((name.into(), offset))
    }

    pub(super) fn name_in_space(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        let offset = u32::try_from(offset).ok()?;
        match space {
            PCFX_MEMORY | PCFX_DRAM => self.name_at(offset),
            PCFX_BIOS => self.name_at(BIOS_BASE.checked_add(offset)?),
            _ => None,
        }
    }

    /// The addresses of the first line at or after a `file:line` request that
    /// has code, sorted. Rewrites the file to the recorded path and fills the
    /// bound line.
    pub(super) fn bind_source_line(&self, rule: &mut Rule) -> Result<Vec<u32>, DebugError> {
        let RuleSelector::SourceLine {
            file,
            line,
            bound_line,
        } = &mut rule.selector
        else {
            return Err(DebugError::Unsupported);
        };
        if *line == 0 {
            return Err(DebugError::InvalidTarget);
        }
        let table = self
            .symbols
            .as_deref()
            .ok_or(DebugError::InvalidTarget)?
            .source();
        let mut pcs = source::bind(table, file, *line, bound_line)?;
        pcs.sort_unstable();
        Ok(pcs)
    }

    /// Break on a name, written plain or as `v810:name`.
    pub(super) fn break_at_name(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let name = name.strip_prefix("v810:").unwrap_or(name);
        let pc = self
            .symbols
            .as_deref()
            .and_then(|symbols| symbols.lookup(name))
            .ok_or(DebugError::InvalidTarget)?;
        self.set_rule(Rule {
            source: PCFX_V810,
            selector: RuleSelector::Instruction { pc },
        })
    }

    pub(super) fn source_excerpt(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        cpu(master).ok()?;
        let table = self.symbols.as_deref()?.source();
        source::excerpt(table, pc.map(canonical), interleaved, |start, rows| {
            self.listing(master, start, rows)
        })
    }
}
