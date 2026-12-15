// SPDX-License-Identifier: MPL-2.0
//! Bounded host history of the retained MD sprite and raster pipeline.
//! A pass is append-only so scheduler discovery/replay can rewind its suffix
//! with a length and loss counters. Field retention happens at session cuts.

use alloc::{collections::VecDeque, vec::Vec};
use core::cell::RefCell;
use top_core::av::md_raster::SpriteScanWindow;
use top_core::{Apply, Event, Flow, Observer, ProbeEvent, Rewind, RunOutcome, Time};
use top_host_api::{MAX_VDP_RASTER_FIELD_EVENTS, MdRasterEvent, VdpRasterField, VdpRasterView};

const FINALIZED_FIELDS: usize = 2;
const _: () = assert!(
    (FINALIZED_FIELDS + 1) * MAX_VDP_RASTER_FIELD_EVENTS * size_of::<MdRasterEvent>()
        <= 8 * 1024 * 1024
);

pub(super) struct Log {
    epoch: u64,
    fields: VecDeque<VdpRasterField>,
    partial: Option<VdpRasterField>,
    evicted_fields: u64,
    gaps: u64,
    scan: SpriteScanWindow,
}

impl Log {
    pub(super) fn new(epoch: u64) -> Self {
        Self {
            epoch,
            fields: VecDeque::new(),
            partial: None,
            evicted_fields: 0,
            gaps: 0,
            scan: SpriteScanWindow::default(),
        }
    }

    pub(super) fn begin(&self, from: Time) -> Pass {
        let used = self
            .partial
            .as_ref()
            .filter(|field| field.end == from)
            .map_or(0, |field| field.records.len());
        Pass {
            from,
            capacity: MAX_VDP_RASTER_FIELD_EVENTS - used,
            records: Vec::new(),
            loss: Loss::default(),
        }
    }

    pub(super) fn retain<R>(&mut self, mut pass: Pass, outcome: &RunOutcome<R>) {
        let (RunOutcome::Reached(end)
        | RunOutcome::Stopped { cut: end, .. }
        | RunOutcome::DeviceStopped { cut: end, .. }
        | RunOutcome::UnknownHardware { cut: end, .. }
        | RunOutcome::MediaFault { cut: end, .. }) = *outcome
        else {
            return;
        };
        if end == pass.from {
            return;
        }
        if self
            .partial
            .as_ref()
            .is_some_and(|field| field.end != pass.from)
            || (self.partial.is_none()
                && self
                    .fields
                    .back()
                    .is_some_and(|field| field.end != pass.from))
        {
            self.partial = None;
            self.scan = SpriteScanWindow::default();
            self.gaps = self.gaps.saturating_add(1);
        }

        // Fold only committed events, after all scheduler rollback and cut filtering.
        pass.records.retain(|event| event.tick < end.edge);
        for event in &mut pass.records {
            self.scan.observe(&mut event.kind);
        }
        let field = self.partial.get_or_insert_with(|| VdpRasterField {
            field_index: None,
            start: pass.from,
            end,
            complete: false,
            records: Vec::new(),
            lost: 0,
            first_lost_tick: None,
        });
        field.end = end;
        if field.records.is_empty() {
            field.records = pass.records;
        } else {
            // Grow geometrically, capped by the power-of-two field bound.
            let capacity = (field.records.len() + pass.records.len()).next_power_of_two();
            if capacity > field.records.capacity() {
                field.records.reserve_exact(capacity - field.records.len());
            }
            field.records.append(&mut pass.records);
        }
        if let Some(tick) = pass.loss.first.filter(|&tick| tick < end.edge) {
            self.scan = SpriteScanWindow::default();
            field.lost = field.lost.saturating_add(pass.loss.count);
            field.first_lost_tick = Some(field.first_lost_tick.map_or(tick, |old| old.min(tick)));
        }
    }

    pub(crate) fn finish_field(&mut self, info: top_core::av::FieldInfo) {
        let end = Time::md(info.end);
        if self.partial.as_ref().is_none_or(|field| field.end != end) {
            return;
        }
        let mut field = self.partial.take().expect("checked above");
        field.field_index = Some(info.index);
        field.complete = info.complete && field.start.edge == info.start;
        if self.fields.len() == FINALIZED_FIELDS {
            self.fields.pop_front();
            self.evicted_fields = self.evicted_fields.saturating_add(1);
        }
        self.fields.push_back(field);
    }

    pub(super) fn view(&self, cut: Time) -> VdpRasterView {
        let fields: Vec<_> = self
            .fields
            .iter()
            .chain(self.partial.as_ref())
            .cloned()
            .map(|mut field| {
                field.records.sort_by_key(|event| event.tick);
                field
            })
            .collect();
        VdpRasterView {
            epoch: self.epoch,
            cut,
            observed_until: fields.last().map(|field| field.end),
            fields,
            evicted_fields: self.evicted_fields,
            gaps: self.gaps,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Loss {
    count: u64,
    first: Option<u64>,
}

pub(super) struct Pass {
    from: Time,
    capacity: usize,
    records: Vec<MdRasterEvent>,
    loss: Loss,
}

impl Pass {
    fn record(&mut self, event: MdRasterEvent) {
        if event.tick < self.from.edge {
            return;
        }
        if self.records.len() < self.capacity {
            self.records.push(event);
        } else {
            self.loss.count = self.loss.count.saturating_add(1);
            self.loss.first = Some(
                self.loss
                    .first
                    .map_or(event.tick, |tick| tick.min(event.tick)),
            );
        }
    }
}

pub(super) struct RasterObserver<'a, O> {
    base: &'a mut O,
    pass: RefCell<&'a mut Pass>,
}

impl<'a, O> RasterObserver<'a, O> {
    pub(super) const fn new(base: &'a mut O, pass: &'a mut Pass) -> Self {
        Self {
            base,
            pass: RefCell::new(pass),
        }
    }
}

pub(super) struct Mark<M>(M, usize, Loss);

impl<O: Rewind> Rewind for RasterObserver<'_, O> {
    type Mark = Mark<O::Mark>;

    fn mark(&mut self) -> Self::Mark {
        let pass = self.pass.get_mut();
        Mark(self.base.mark(), pass.records.len(), pass.loss)
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(&mark.0);
        let pass = self.pass.get_mut();
        pass.records.truncate(mark.1);
        pass.loss = mark.2;
    }
}

impl<O: Observer> Observer for RasterObserver<'_, O> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = O::BUS_PROBES;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    const VDP_RASTER: bool = true;
    const MD_RAM_WRITES: bool = O::MD_RAM_WRITES;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;
    const MD_EVENTS: bool = O::MD_EVENTS;
    const RULE_EVENTS: bool = O::RULE_EVENTS;

    fn md_vdp_raster(&self, event: MdRasterEvent) {
        self.pass.borrow_mut().record(event);
    }
    fn wants_vdp_fifo(&self) -> bool {
        self.base.wants_vdp_fifo()
    }
    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.base.md_vdp_fifo(event);
    }
    fn wants_bus_irq(&self) -> bool {
        self.base.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.base.md_bus_irq(event);
    }
    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        self.base.md_ram_write(write);
    }
    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }
    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        stop: impl FnMut(u16, Time, u64, u16, Self::Reason),
    ) -> Time {
        self.base.md_finish(from, until, stop)
    }
    fn md_fact(&self, fact: top_core::observe::ObservationFact) {
        self.base.md_fact(fact);
    }
    fn md_announced_handler(&self, fact: &top_core::observe::ObservationFact) {
        self.base.md_announced_handler(fact);
    }
    fn md_instruction(&self, master: u8, start: top_core::observe::InstructionStart) {
        self.base.md_instruction(master, start);
    }
    fn md_bytes(&self, master: u8, addr: u32, bytes: &[u8]) {
        self.base.md_bytes(master, addr, bytes);
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.base.wants_pc_registers(master, pc)
    }
    fn md_registers(&mut self, regs: Option<top_core::observe::RegisterSample>) {
        self.base.md_registers(regs);
    }
    fn apply(&mut self, target: u16, apply: &Apply) {
        self.base.apply(target, apply);
    }
    fn event(&mut self, master: u8, event: &Event) {
        self.base.event(master, event);
    }
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.base.probe(event, resumed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::{MdRasterBeam, MdRasterEventKind};

    fn event(tick: u64) -> MdRasterEvent {
        MdRasterEvent {
            tick,
            beam: MdRasterBeam {
                counters: top_core::observe::RasterPosition::default(),
                line: 42,
                h40: true,
            },
            kind: MdRasterEventKind::WindowLatch { window: [0; 2] },
        }
    }

    #[test]
    fn raster_capture_keeps_scan_across_cuts_but_discards_it_on_gaps() {
        use MdRasterEventKind::{SpriteScanCheckpoint, SpriteScanEnd, SpriteScanFrozen};
        let mut log = Log::new(1);
        for (start, tick, kind) in [
            (
                0,
                1,
                SpriteScanFrozen {
                    reset_target: Some(44),
                },
            ),
            (10, 11, SpriteScanCheckpoint),
            (
                20,
                21,
                SpriteScanFrozen {
                    reset_target: Some(45),
                },
            ),
            (40, 41, SpriteScanCheckpoint),
        ] {
            let mut pass = log.begin(Time::md(start));
            pass.record(MdRasterEvent {
                kind,
                ..event(tick)
            });
            log.retain(pass, &RunOutcome::<()>::Reached(Time::md(start + 10)));
            if start == 10 {
                assert_eq!(
                    log.view(Time::md(20)).fields[0].records[1].kind,
                    SpriteScanEnd {
                        target: 44,
                        scanned: 0,
                        selected: 0,
                        reason: top_host_api::SpriteScanEnd::Frozen,
                    }
                );
            }
        }
        let view = log.view(Time::md(50));
        assert_eq!(view.gaps, 1);
        assert_eq!(view.fields[0].records[0].kind, SpriteScanCheckpoint);
    }

    #[test]
    fn raster_capture_saturation_and_rewind_report_only_retained_losses() {
        let mut log = Log::new(1);
        let mut pass = log.begin(Time::md(10));
        let mut base = top_core::Silent;
        let mut observer = RasterObserver::new(&mut base, &mut pass);
        observer.md_vdp_raster(event(12));
        let mark = observer.mark();
        for _ in 0..=MAX_VDP_RASTER_FIELD_EVENTS {
            observer.md_vdp_raster(event(20));
        }
        observer.rewind(&mark);
        observer.md_vdp_raster(event(13));
        log.retain(pass, &RunOutcome::<()>::Reached(Time::md(20)));
        let retained = log.view(Time::md(20));
        assert_eq!(
            (retained.fields[0].records.len(), retained.fields[0].lost),
            (2, 0)
        );

        let mut pass = log.begin(Time::md(20));
        for _ in 0..MAX_VDP_RASTER_FIELD_EVENTS {
            pass.record(event(22));
        }
        log.retain(pass, &RunOutcome::<()>::Reached(Time::md(30)));
        let full = log.view(Time::md(30));
        assert_eq!(full.fields[0].records.len(), MAX_VDP_RASTER_FIELD_EVENTS);
        assert_eq!(full.fields[0].lost, 2);
        assert_eq!(full.fields[0].first_lost_tick, Some(22));

        let mut pass = log.begin(Time::md(30));
        pass.record(event(32));
        log.retain(pass, &RunOutcome::<()>::InvalidTarget);
        assert_eq!(log.view(Time::md(30)), full);
    }
}
