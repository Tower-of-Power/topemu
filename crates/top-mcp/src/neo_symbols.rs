// SPDX-License-Identifier: MPL-2.0
//! Bind Neo Geo names only to verified cartridge windows or retained CD
//! installations. Live CD projections also require a surviving byte range.

use std::ops::Range;
use top_host_api::{
    DebugError, NgcdOverlay, Probe, SourceId,
    evidence::{InstructionMapping, OccurrenceId},
};
use top_probe::neogeo::SymbolStore;
use top_session::{NEO_M68K, NEO_Z80};

use crate::{Result, ToolError};

pub(crate) fn store(mapping: &InstructionMapping) -> Option<SymbolStore> {
    let id = mapping.scope.plane().store.0;
    match (mapping.slot, mapping.scope.cpu()?, id) {
        (Some(_), NEO_M68K, 1) => Some(SymbolStore::Bios),
        (Some(_), NEO_M68K, 2) => Some(SymbolStore::WorkRam),
        (Some(_), NEO_Z80, 3) => Some(SymbolStore::Sm1),
        (Some(_), NEO_Z80, 4) | (None, NEO_Z80, 8) => Some(SymbolStore::SoundRam),
        (Some(slot), cpu, _) => {
            let base = 0x100 + 16 * u16::try_from(slot).ok().filter(|&s| s < 6)?;
            match (cpu, id.checked_sub(base)?) {
                (NEO_M68K, 0) => Some(SymbolStore::P),
                (NEO_Z80, 1) => Some(SymbolStore::M1),
                (NEO_M68K, 2) => Some(SymbolStore::CartRam),
                (NEO_M68K, 3) => Some(SymbolStore::PvcRam),
                _ => None,
            }
        }
        (None, NEO_M68K, 2) => Some(SymbolStore::ProgramRam),
        _ => None,
    }
}

pub(crate) fn address(mapping: &InstructionMapping, text: &str) -> Option<u64> {
    store(mapping)?.address(mapping.scope, mapping.bank, text)
}

pub(crate) struct Window {
    pub mapping: InstructionMapping,
    pub range: Range<u64>,
}

impl Window {
    pub fn contains(&self, source: SourceId, pc: u64) -> bool {
        self.mapping.scope.cpu() == Some(source) && self.range.contains(&pc)
    }
}

#[derive(Default)]
pub(crate) struct Windows {
    pub rows: Vec<Window>,
    pub image: Option<NgcdOverlay>,
}

impl Windows {
    pub fn read(probe: &dyn Probe, selected: Option<OccurrenceId>) -> Result<Self> {
        let mut result = Self::default();
        if let Some(id) = selected {
            let image = probe
                .ngcd_ext()
                .ok_or(DebugError::Unsupported)?
                .ngcd_overlays()?
                .images
                .into_iter()
                .find(|i| i.generation.occurrence == id)
                .ok_or_else(|| ToolError::new("Unknown or evicted NGCD generation."))?;
            let scope = image.scope.ok_or(DebugError::InvalidTarget)?;
            result.rows.push(Window {
                mapping: InstructionMapping {
                    scope,
                    slot: None,
                    bank: None,
                },
                range: scope.logical(),
            });
            result.image = Some(image);
        } else if let Some(cd) = probe.ngcd_ext() {
            let history = match cd.ngcd_overlays() {
                Ok(history) => history,
                Err(DebugError::Unavailable | DebugError::Unsupported) => return Ok(result),
                Err(error) => return Err(error.into()),
            };
            let state = cd.ngcd_state()?;
            if !history.lost_continuity && state.cut == history.cut {
                for image in history.images {
                    let Some(scope) = image.scope else { continue };
                    for part in image.active {
                        let start = if state.rom_vectors && scope.cpu() == Some(NEO_M68K) {
                            part.start.max(0x80)
                        } else {
                            part.start
                        };
                        if start < part.end {
                            result.rows.push(Window {
                                mapping: InstructionMapping {
                                    scope,
                                    slot: None,
                                    bank: None,
                                },
                                range: start..part.end,
                            });
                        }
                    }
                }
            }
        } else if let Some(cart) = probe.neogeo_ext() {
            for mapping in cart.neogeo_symbol_windows()? {
                result.rows.push(Window {
                    mapping,
                    range: mapping.scope.logical(),
                });
            }
        }
        Ok(result)
    }

    pub fn resolve(&self, source: SourceId, text: &str) -> Result<(&Window, u64)> {
        let mut matches = self.rows.iter().filter_map(|row| {
            let pc = address(&row.mapping, text)?;
            row.contains(source, pc).then_some((row, pc))
        });
        let Some(found) = matches.next() else {
            return Err(ToolError::new("Invalid or unmapped Neo Geo address."));
        };
        if matches.next().is_some() {
            return Err(ToolError::new(
                "Ambiguous physical address. Select a logical window.",
            ));
        }
        Ok(found)
    }
}
