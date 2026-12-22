// SPDX-License-Identifier: MPL-2.0
//! Retained CPU issue/effect and ordered DMA reads for memory tools and CDL.

use top_core::a7800::BoardEvent;
use top_host_api::{A7800Page, A7800Probe};

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::Memory)
}

impl Collect for Event {
    const LIMIT: usize = 192 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::CpuIssue { .. }
            | BoardEvent::CpuStrobe { .. }
            | BoardEvent::DmaRead { .. } => Some(Self(event)),
            _ => None,
        }
    }
}

impl super::A7800Session {
    /// Read-only cartridge mapping and storage inspection at the retained cut.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_cartridge(
        &self,
    ) -> Result<&dyn top_core::a7800::CartridgeInspect, top_host_api::DebugError> {
        self.admit_debug()?;
        Ok(self.system.a7800_cartridge())
    }

    /// The installed BIOS physical ROM.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_bios(&self) -> Result<&[u8], top_host_api::DebugError> {
        self.admit_debug()?;
        Ok(self.system.a7800_bios_rom())
    }
}
