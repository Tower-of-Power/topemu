// SPDX-License-Identifier: MPL-2.0
//! Retained connector and TIA write candidates, with Sally pin samples.

use top_core::a7800::BoardEvent;
use top_host_api::{A7800Page, A7800Probe};

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::Audio)
}

impl Collect for Event {
    const LIMIT: usize = 96 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::CpuStrobe {
                proposal:
                    top_core::a7800::SallyProposal {
                        direction: top_core::a7800::SallyDirection::Write(_),
                        ..
                    },
                ..
            }
            | BoardEvent::CpuSample { .. } => Some(Self(event)),
            _ => None,
        }
    }
}

impl super::A7800Session {
    /// Current TIA channel and fitted cartridge POKEY views at the same cut.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_sound(
        &self,
    ) -> Result<
        (
            top_core::a7800::TiaSoundView,
            [Option<top_core::a7800::PokeyDebugView>; 2],
        ),
        top_host_api::DebugError,
    > {
        self.admit_debug()?;
        Ok((
            self.system.a7800_tia_sound(),
            self.system.a7800_pokey_debug(),
        ))
    }
}
