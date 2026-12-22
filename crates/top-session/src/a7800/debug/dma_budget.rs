// SPDX-License-Identifier: MPL-2.0
//! Retained CPU issue/effect/hold and DMA, DLI and input activity on the reference grid.

use top_core::a7800::BoardEvent;
use top_host_api::{A7800Page, A7800Probe};

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::DmaBudget)
}

impl Collect for Event {
    const LIMIT: usize = 256 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::CpuIssue { .. }
            | BoardEvent::CpuStrobe { .. }
            | BoardEvent::CpuHold { .. }
            | BoardEvent::CpuSample { .. }
            | BoardEvent::DmaRead { .. }
            | BoardEvent::DmaComplete { .. }
            | BoardEvent::DmaRelease { .. }
            | BoardEvent::Dli { .. }
            | BoardEvent::Input { .. } => Some(Self(event)),
            BoardEvent::MariaDot { .. } => None,
        }
    }
}
