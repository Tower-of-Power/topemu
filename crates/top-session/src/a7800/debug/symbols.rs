// SPDX-License-Identifier: MPL-2.0
//! Retained executed opcode fetch issues and their logical addresses.

use top_core::a7800::BoardEvent;
use top_host_api::{A7800Page, A7800Probe};

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::Symbols)
}

impl Collect for Event {
    const LIMIT: usize = 32 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::CpuIssue { proposal, .. }
                if proposal.kind == top_core::a7800::SallyAccessKind::Opcode =>
            {
                Some(Self(event))
            }
            _ => None,
        }
    }
}

use alloc::{format, vec::Vec};
use top_core::{
    System,
    a7800::{A7800, A7800DebugExt, A7800Ext, BusMaster},
};
use top_host_api::{DebugError, ListingLine, Location, SourceRow, SourceView};
use top_probe::mos6502;

use super::{A7800Session, Step};
pub use top_probe::a7800::{A7800Symbols, Sidecar, detect};

impl Event {
    /// Logical SALLY address and optional offset into the stripped cartridge.
    #[must_use]
    pub const fn place(self) -> Option<(u16, Option<usize>)> {
        if let BoardEvent::CpuIssue {
            proposal, cart_rom, ..
        } = self.0
        {
            Some((proposal.logical_address, cart_rom))
        } else {
            None
        }
    }
}

pub(super) fn opcode(event: BoardEvent) -> Option<(u16, Option<u32>)> {
    let (pc, image) = <Event as Collect>::capture(event)?.place()?;
    Some((pc, image.and_then(|offset| u32::try_from(offset).ok())))
}

pub(super) fn image_at(system: &System<A7800>, pc: u16) -> Option<u32> {
    u32::try_from(system.a7800_rom_offset(pc)?).ok()
}

pub(super) fn line_key(
    symbols: &A7800Symbols,
    pc: u16,
    image: Option<u32>,
) -> Option<(usize, u32)> {
    let source = symbols.source();
    source
        .line_key(u32::from(pc), image)
        .or_else(|| source.line_key(u32::from(pc), None))
}

impl A7800Session {
    /// Install host-side debug metadata. It is independent of machine state.
    pub fn set_symbols(&mut self, symbols: A7800Symbols) {
        let observer = &mut self.debugger().observer;
        observer.symbols = symbols;
        if matches!(observer.step, Some(Step::Opcode { .. })) {
            observer.step = None;
        }
    }

    pub(super) fn debug_symbols(&self) -> Option<&A7800Symbols> {
        self.debugger
            .as_ref()
            .map(|debugger| &debugger.observer.symbols)
    }

    pub(super) fn name_at(
        &self,
        pc: u16,
        image: Option<u32>,
    ) -> Option<(alloc::string::String, u32)> {
        let (name, distance) = self.debug_symbols()?.resolve(pc, image)?;
        Some((name.into(), distance))
    }

    pub(super) fn opcode_location(&self) -> Result<Location, DebugError> {
        let pc = self
            .system
            .a7800_opcode_boundary()
            .ok_or(DebugError::Unavailable)?
            .0;
        Ok(Location {
            pc: u32::from(pc),
            bytes: self.instruction_bytes(pc),
            complete: true,
            label: self.name_at(pc, image_at(&self.system, pc)),
        })
    }

    fn instruction_bytes(&self, pc: u16) -> Vec<u8> {
        let peek = |pc| self.system.a7800_peek(BusMaster::Sally, pc);
        let opcode = peek(pc);
        let size = mos6502::instruction_len(opcode);
        let mut bytes = Vec::with_capacity(size);
        bytes.push(opcode);
        bytes.extend((1..u16::try_from(size).unwrap_or(1)).map(|at| peek(pc.wrapping_add(at))));
        bytes
    }

    pub(super) fn opcode_listing(&self, mut pc: u16, count: usize) -> Vec<ListingLine> {
        let name = |pc| self.name_at(pc, image_at(&self.system, pc));
        let mut listing = Vec::new();
        for _ in 0..count.min(256) {
            let bytes = self.instruction_bytes(pc);
            let Some(decoded) = mos6502::decode(pc, &bytes) else {
                break;
            };
            let text = decoded.marked_text();
            let target = decoded.target.and_then(name);
            let address = pc;
            pc = pc.wrapping_add(u16::try_from(bytes.len()).unwrap_or(1));
            listing.push(ListingLine {
                pc: u32::from(address),
                bytes,
                label: name(address),
                text,
                target,
            });
        }
        listing
    }

    pub(super) fn source_excerpt(&self, pc: Option<u32>, interleaved: bool) -> Option<SourceView> {
        let source = self.debug_symbols()?.source();
        if !source.has_data() {
            return None;
        }
        let line = pc.and_then(|pc| {
            let image = image_at(&self.system, u16::try_from(pc).ok()?);
            source
                .line_for(pc, image)
                .or_else(|| source.line_for(pc, None))
        });
        let Some((file, current_line)) = line else {
            return Some(SourceView::Unavailable(
                "No source line for the current instruction.".into(),
            ));
        };
        let mut lines = Vec::new();
        let diagnostic = match source.text(file) {
            Some(Ok(text)) => {
                let first = current_line.saturating_sub(6).max(1);
                let last = current_line.saturating_add(6);
                for (line, text) in (first..=last).zip(text.lines().skip((first - 1) as usize)) {
                    let places = source.places_for(file, line);
                    let mut listing = Vec::new();
                    let mut listing_truncated = false;
                    if interleaved {
                        listing_truncated = places.len() > 8;
                        for place in places.iter().take(8) {
                            if place.image.is_none_or(|offset| {
                                image_at(&self.system, place.address) == Some(offset)
                            }) {
                                listing.extend(self.opcode_listing(place.address, 1));
                            } else {
                                listing_truncated = true;
                            }
                        }
                    }
                    lines.push(SourceRow {
                        line,
                        text: text.chars().take(512).collect(),
                        can_break: !places.is_empty(),
                        listing,
                        listing_truncated,
                    });
                }
                (lines.iter().all(|row| row.line != current_line))
                    .then(|| format!("Source file has no line {current_line}."))
            }
            Some(Err(message)) => Some(message.into()),
            None => Some(format!("Source file unavailable: {file}")),
        };
        Some(SourceView::Excerpt {
            file: file.into(),
            current_line,
            lines,
            diagnostic,
        })
    }
}
