// SPDX-License-Identifier: MPL-2.0
//! Host-only source and symbol bindings.

use alloc::{format, string::String, sync::Arc, vec::Vec};
use top_host_api::{DebugError, GBA_ARM, Probe, Rule, RuleId, RuleSelector, SourceId};
use top_probe::symbols::gba::{GbaSymbols, MAX_SIDECAR_BYTES, SIDECAR_EXTENSIONS};

use super::GbaSession;

impl GbaSession {
    /// Replace debugger metadata. Remove source rules bound to the old table.
    pub fn set_symbols(&mut self, symbols: GbaSymbols) {
        self.symbols = Arc::new(symbols);
        if let Some(debug) = &mut self.debugger {
            debug.symbols = self.symbols.clone();
            if debug
                .step
                .is_some_and(|step| matches!(step.goal, super::Goal::Source(_)))
            {
                debug.step = None;
            }
            debug
                .host_rules
                .retain(|rule| !matches!(rule.selector, super::Selector::Source(_)));
            debug.revision = debug.revision.wrapping_add(1);
        }
    }

    /// Discover sidecars by basename, with appended extensions as fallbacks.
    /// The host supplies bounded file and source readers. Missing files are
    /// routine, and an individual failure becomes a diagnostic.
    pub fn gba_load_symbols(
        &mut self,
        image_name: &str,
        mut read: impl FnMut(&str, usize) -> Result<Option<Vec<u8>>, String>,
        source: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) -> Vec<String> {
        let stem = image_name
            .rsplit_once('.')
            .map_or(image_name, |(stem, _)| stem);
        let mut symbols = GbaSymbols::default();
        let mut messages = Vec::new();
        for extension in SIDECAR_EXTENSIONS {
            for candidate in
                [stem, image_name]
                    .into_iter()
                    .take(if stem == image_name { 1 } else { 2 })
            {
                let name = format!("{candidate}.{extension}");
                match read(&name, MAX_SIDECAR_BYTES) {
                    Ok(None) => {}
                    Ok(Some(bytes)) => match symbols.import(&bytes) {
                        Ok(warnings) => {
                            messages.extend(
                                warnings
                                    .into_iter()
                                    .map(|warning| format!("{name}: {warning}")),
                            );
                            break;
                        }
                        Err(error) => messages.push(format!("{name}: {error}")),
                    },
                    Err(error) => messages.push(format!("{name}: {error}")),
                }
            }
        }
        symbols.load_sources(source);
        self.set_symbols(symbols);
        messages
    }

    /// The host metadata loaded for this session.
    #[must_use]
    pub fn symbols(&self) -> &GbaSymbols {
        &self.symbols
    }

    pub(super) fn name_at(&self, pc: u32) -> Option<(String, u32)> {
        self.symbols
            .resolve(pc)
            .map(|(name, offset)| (name.into(), offset))
    }

    pub(super) fn break_on_name(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let pc = self
            .symbols
            .lookup(name.strip_prefix("arm:").unwrap_or(name))
            .ok_or(DebugError::InvalidTarget)?;
        self.set_rule(Rule {
            source: GBA_ARM,
            selector: RuleSelector::Instruction { pc },
        })
    }

    pub(super) fn source_at(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<top_host_api::SourceView> {
        crate::debug::source::excerpt(self.symbols.source(), pc, interleaved, |start, rows| {
            self.listing(master, start, rows)
        })
    }
}
