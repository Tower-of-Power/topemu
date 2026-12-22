// SPDX-License-Identifier: MPL-2.0
//! Bounded field history for the PC-FX observer.

use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use top_core::{System, Time, pcfx::Pcfx};
use top_host_api::{PcfxEvent, PcfxEventField, PcfxEventKind, PcfxEventsView};

const FIELDS: usize = 3;
const RECENT_COMMANDS: usize = 32;
// Two KING slots per fetch dot over the active picture, plus other devices.
const EVENTS_PER_FIELD: usize = 160_000;

#[derive(Clone, Copy, Default)]
pub(crate) struct Mark {
    len: usize,
    lost: u32,
    irq: Option<(u8, Option<u8>)>,
    aurora: Option<(u8, u16)>,
}

pub(crate) struct Capture {
    fields: VecDeque<PcfxEventField>,
    pending: Vec<PcfxEvent>,
    recent_commands: VecDeque<PcfxEvent>,
    mark: Mark,
    started: u64,
}

impl Capture {
    pub(crate) fn new(started: u64) -> Self {
        Self {
            fields: VecDeque::new(),
            pending: Vec::new(),
            recent_commands: VecDeque::new(),
            mark: Mark::default(),
            started,
        }
    }

    pub(super) fn record(&mut self, event: PcfxEvent) {
        if let PcfxEventKind::Irq { lines, level } = event.kind {
            if self.mark.irq.unwrap_or((0, None)) == (lines, level) {
                return;
            }
            self.mark.irq = Some((lines, level));
        }
        if let PcfxEventKind::AuroraState { front, causes } = event.kind {
            if self.mark.aurora == Some((front, causes)) {
                return;
            }
            self.mark.aurora = Some((front, causes));
        }
        if self.pending.len() < EVENTS_PER_FIELD {
            self.pending.push(event);
        } else {
            self.mark.lost = self.mark.lost.saturating_add(1);
        }
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            len: self.pending.len(),
            ..self.mark
        }
    }

    pub(super) fn rewind(&mut self, mark: Mark) {
        self.pending.truncate(mark.len);
        self.mark = mark;
    }

    pub(crate) fn finish(&mut self, cut: Time, (index, start, end): (u64, u64, u64)) {
        let pending = core::mem::take(&mut self.pending);
        for event in pending.iter().filter(|event| event.at.edge < cut.edge) {
            if matches!(event.kind, PcfxEventKind::AuroraCommand { .. }) {
                if self.recent_commands.len() == RECENT_COMMANDS {
                    self.recent_commands.pop_front();
                }
                self.recent_commands.push_back(*event);
            }
            let beam = event.beam;
            let field = self.field(beam.field, beam.field_start);
            if field.events.len() < EVENTS_PER_FIELD {
                Arc::make_mut(&mut field.events).push(*event);
            } else {
                field.lost = field.lost.saturating_add(1);
            }
        }
        let lost = core::mem::take(&mut self.mark.lost);
        let field = self.field(index, start);
        field.lost = field.lost.saturating_add(lost);
        field.closed = cut.edge == end;
        self.pending = pending;
        self.pending.clear();
    }

    fn field(&mut self, index: u64, start: u64) -> &mut PcfxEventField {
        if self.fields.back().is_none_or(|field| field.start != start) {
            if let Some(previous) = self.fields.back_mut() {
                previous.partial |= previous.index == index;
                previous.closed = true;
            }
            if self.fields.len() == FIELDS {
                self.fields.pop_front();
            }
            self.fields.push_back(PcfxEventField {
                index,
                start,
                partial: self.started > start,
                closed: false,
                lost: 0,
                events: Arc::default(),
            });
        }
        self.fields.back_mut().expect("field was just ensured")
    }

    pub(crate) fn recent_aurora_commands(&self) -> Vec<PcfxEvent> {
        self.recent_commands.iter().rev().copied().collect()
    }

    pub(crate) fn view(&self, cut: Time, epoch: u64, aurora: bool) -> PcfxEventsView {
        PcfxEventsView {
            epoch,
            cut,
            last_dot: System::<Pcfx>::PCFX_EVENT_LAST_DOT,
            aurora,
            fields: self.fields.iter().cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::PcfxBeam;

    fn irq(tick: u64, lines: u8) -> PcfxEvent {
        PcfxEvent {
            at: Time::pcfx(tick),
            beam: PcfxBeam {
                field: 0,
                field_start: 0,
                line: 42,
                dot: 13,
            },
            kind: PcfxEventKind::Irq { lines, level: None },
        }
    }

    #[test]
    fn replay_discards_speculative_edges_and_restores_irq_deduplication() {
        let mut capture = Capture::new(0);
        capture.record(irq(1, 1));
        let mark = capture.mark();
        capture.record(irq(2, 0));
        capture.rewind(mark);
        capture.record(irq(2, 0));
        capture.record(irq(3, 0));
        capture.finish(Time::pcfx(4), (0, 0, 4));
        let field = &capture.fields[0];
        assert_eq!(field.events.as_slice(), &[irq(1, 1), irq(2, 0)]);
        assert!(field.closed);
        assert!(!field.partial);
    }

    #[test]
    fn mid_field_capture_and_reset_end_partial_fields() {
        let mut capture = Capture::new(1);
        capture.record(irq(1, 1));
        capture.finish(Time::pcfx(2), (0, 0, 18));
        assert!(capture.fields[0].partial);
        capture.finish(Time::pcfx(4), (0, 3, 21));
        capture.finish(Time::pcfx(5), (0, 4, 22));
        assert!(capture.fields[1].partial);
        assert!(capture.fields[1].closed);
        assert!(!capture.fields[2].partial);
    }
}
