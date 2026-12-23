// SPDX-License-Identifier: MPL-2.0
//! Field-local ANTIC capture, rolled back with the shared Inspect observer. The
//! Atari XEGS session shares it.

use alloc::{vec, vec::Vec};

use top_core::{
    ProbeEvent,
    a5200::debug_bus::{Detail, Event, Interrupt, Owner},
};
use top_host_api::{
    A5200_CYCLES, A5200_LINES, A5200CycleBudget, A5200DmaSlot, A5200DmaView, A5200VideoEvent,
};

use super::A5200Session;

// Each slot has one owner and at most a handful of transfers and edges.
// A PAL field has the most lines.
const MAX_EVENTS: usize = 8 * A5200_CYCLES * 312;

#[derive(Default)]
pub(crate) struct Capture {
    pub(crate) events: Vec<A5200VideoEvent>,
    pc: Option<u16>,
}

#[derive(Clone, Copy)]
pub(crate) struct Mark {
    len: usize,
    pc: Option<u16>,
}

impl Capture {
    pub(crate) fn mark(&self) -> Mark {
        Mark {
            len: self.events.len(),
            pc: self.pc,
        }
    }

    pub(crate) fn rewind(&mut self, mark: Mark) {
        self.events.truncate(mark.len);
        self.pc = mark.pc;
    }

    pub(crate) fn reset_pc(&mut self) {
        self.pc = None;
    }

    pub(crate) fn probe(&mut self, probe: &ProbeEvent) {
        if let ProbeEvent::Insn { pc, .. } | ProbeEvent::HandlerEntry { pc, .. } = *probe {
            self.pc = u16::try_from(pc).ok();
        }
    }

    pub(crate) fn record(&mut self, event: Event) {
        match event.detail {
            Detail::InterruptEntry { pc, .. } => self.pc = Some(pc),
            Detail::Reset => self.reset_pc(),
            _ => {}
        }
        let keep = match event.detail {
            Detail::Slot { .. } | Detail::NmiEdge { .. } | Detail::InterruptEntry { .. } => true,
            Detail::Read { owner, .. } => owner != Owner::Cpu,
            Detail::Write { register, .. } => register.is_some(),
            _ => false,
        };
        if keep && self.events.len() < MAX_EVENTS {
            self.events.push(A5200VideoEvent {
                position: event.position,
                detail: event.detail,
                pc: self.pc,
            });
        }
    }
}

impl Capture {
    /// The events of the newest frame.
    pub(crate) fn last_frame(&self) -> &[A5200VideoEvent] {
        let Some(last) = self.events.last() else {
            return &[];
        };
        let start = self
            .events
            .partition_point(|event| event.position.frame != last.position.frame);
        &self.events[start..]
    }
}

impl A5200Session {
    pub(super) fn video_events(&self) -> &[A5200VideoEvent] {
        self.staging
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.video.as_ref())
            .map_or(&[], Capture::last_frame)
    }

    pub(super) fn dma_view(&self) -> A5200DmaView {
        project(self.video_events(), A5200_LINES)
    }
}

/// Lay the events of one frame out over a field of `lines` lines.
pub(crate) fn project(events: &[A5200VideoEvent], lines: usize) -> A5200DmaView {
    let mut view = A5200DmaView {
        frame: events.last().map(|event| event.position.frame),
        slots: vec![A5200DmaSlot::default(); lines * A5200_CYCLES],
        lines: vec![A5200CycleBudget::default(); lines],
        events: Vec::new(),
        dli: A5200CycleBudget::default(),
        vbi: A5200CycleBudget::default(),
        screen: A5200CycleBudget::default(),
    };
    let mut dli = vec![false; lines];
    for &event in events {
        let line = usize::from(event.position.scanline);
        let cycle = usize::from(event.position.cycle);
        if line >= lines || cycle >= A5200_CYCLES {
            continue;
        }
        if let Detail::Slot { owner } = event.detail {
            let slot = &mut view.slots[line * A5200_CYCLES + cycle];
            slot.owner = Some(owner);
            slot.pc = event.pc;
        } else {
            if matches!(
                event.detail,
                Detail::NmiEdge {
                    source: Interrupt::Dli,
                    ..
                }
            ) {
                dli[line] = true;
            }
            view.events.push(event);
        }
    }
    for (line, slots) in view.slots.chunks_exact(A5200_CYCLES).enumerate() {
        let mut budget = A5200CycleBudget::default();
        for slot in slots {
            budget.observed += u16::from(slot.owner.is_some());
            budget.cpu += u16::from(slot.owner == Some(Owner::Cpu));
        }
        view.lines[line] = budget;
        let region = if (8..248).contains(&line) {
            &mut view.screen
        } else {
            &mut view.vbi
        };
        add_budget(region, budget);
        if dli[line] {
            add_budget(&mut view.dli, budget);
        }
    }
    view
}

fn add_budget(total: &mut A5200CycleBudget, line: A5200CycleBudget) {
    total.cpu += line.cpu;
    total.observed += line.observed;
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::A5200Position;

    #[test]
    fn replay_discards_slots_and_restores_pc() {
        let mut capture = Capture::default();
        let probe = |pc| ProbeEvent::Insn {
            master: 0,
            pc,
            at: 0,
        };
        capture.probe(&probe(0x4000));
        let mark = capture.mark();
        capture.probe(&probe(0x4567));
        let mut event = Event {
            at: top_core::Time::md(0),
            position: A5200Position {
                frame: 3,
                scanline: 8,
                cycle: 0,
            },
            detail: Detail::Slot {
                owner: Owner::Refresh,
            },
        };
        capture.record(event);
        capture.rewind(mark);
        assert!(capture.events.is_empty());
        capture.record(event);
        event.position.cycle = 1;
        event.detail = Detail::Slot { owner: Owner::Cpu };
        capture.record(event);
        event.detail = Detail::NmiEdge {
            source: Interrupt::Dli,
            already_pending: false,
        };
        capture.record(event);
        let view = project(&capture.events, A5200_LINES);
        assert_eq!(view.slots[8 * A5200_CYCLES].pc, Some(0x4000));
        assert_eq!(view.slots[8 * A5200_CYCLES + 2].owner, None);
        assert_eq!(
            view.lines[8],
            A5200CycleBudget {
                cpu: 1,
                observed: 2
            }
        );
        assert_eq!(view.dli, view.screen);
        assert_eq!(view.vbi.observed, 0);
        assert_eq!(view.events.len(), 1);
    }
}
