// SPDX-License-Identifier: MPL-2.0
//! Retained passive evidence for bus, DMA, DLI, mux and input diagnostics.

use top_core::a7800::BoardEvent;
use top_host_api::{A7800Page, A7800Probe};

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::Guest)
}

impl Collect for Event {
    const LIMIT: usize = 256 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::CpuIssue { .. }
            | BoardEvent::CpuStrobe { .. }
            | BoardEvent::CpuSample { .. }
            | BoardEvent::DmaRead { .. }
            | BoardEvent::DmaComplete { .. }
            | BoardEvent::DmaRelease { .. }
            | BoardEvent::Dli { .. }
            | BoardEvent::Input { .. } => Some(Self(event)),
            _ => None,
        }
    }
}

impl super::A7800Session {
    /// Static evidence from the resolver, independent of the captured interval.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_loader_conflicts(
        &self,
    ) -> Result<top_core::cartridge::a7800::Conflicts, top_host_api::DebugError> {
        self.admit_debug()?;
        Ok(self.cartridge_conflicts)
    }

    /// Sally JAM and the current controller and switch levels.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_pins(
        &self,
    ) -> Result<(bool, top_core::a7800::InputPins), top_host_api::DebugError> {
        self.admit_debug()?;
        Ok((self.system.a7800_jammed(), self.system.a7800_input_pins()))
    }
}
