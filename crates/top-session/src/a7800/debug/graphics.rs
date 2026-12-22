// SPDX-License-Identifier: MPL-2.0
//! Retained full MARIA raster with mux, DMA provenance and CPU writes.

use top_core::a7800::BoardEvent;
use top_host_api::{A7800Page, A7800Probe};

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::Graphics)
}

impl Collect for Event {
    const LIMIT: usize = 256 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::MariaDot { .. }
            | BoardEvent::DmaRead { .. }
            | BoardEvent::DmaComplete { .. }
            | BoardEvent::CpuStrobe {
                proposal:
                    top_core::a7800::SallyProposal {
                        direction: top_core::a7800::SallyDirection::Write(_),
                        ..
                    },
                ..
            } => Some(Self(event)),
            _ => None,
        }
    }
}

impl super::A7800Session {
    /// Raw MARIA line-buffer rows at the retained cut, in physical bank order.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_line_ram(&self) -> Result<&[u8], top_host_api::DebugError> {
        self.admit_debug()?;
        Ok(self.system.a7800_line_ram())
    }
}
