// SPDX-License-Identifier: MPL-2.0
//! The SNES debugger's bounded, session-owned raster event history.

use alloc::{collections::VecDeque, vec::Vec};

use top_core::{
    Time,
    snes::{
        EventAccess, EventBeam, EventOrigin, LatchSource, RasterEvent, RasterEventKind,
        witness::BusSource,
    },
};
use top_host_api::{
    MAX_SNES_EVENT_FIELDS, MAX_SNES_FIELD_EVENTS, SnesEvent, SnesEventAccess, SnesEventField,
    SnesEventKind, SnesEventLatch, SnesEventTarget, SnesEventsView,
    snes::{CPU, SMP},
};

#[derive(Default)]
pub(crate) struct SnesEventsLog {
    epoch: u64,
    seq: u64,
    finished: VecDeque<SnesEventField>,
    open: Option<SnesEventField>,
    aligned: bool,
    pub(super) port_latest: [Option<SnesEvent>; 16],
    pub(super) math_start: [Option<u8>; 2],
}

impl SnesEventsLog {
    pub(crate) fn clear(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Self::default()
        };
    }

    fn finish_field(&mut self) {
        if let Some(mut field) = self.open.take() {
            field.complete = self.aligned;
            if self.finished.len() == MAX_SNES_EVENT_FIELDS {
                self.finished.pop_front();
            }
            self.finished.push_back(field);
        }
        self.aligned = false;
    }

    pub(crate) fn record(&mut self, raw: RasterEvent) {
        match raw.kind {
            RasterEventKind::Reset => {
                self.clear();
                return;
            }
            RasterEventKind::FieldStart => {
                self.finish_field();
                self.aligned = true;
            }
            _ => {}
        }
        if self
            .open
            .as_ref()
            .is_some_and(|field| field.index != raw.beam.field)
        {
            self.finish_field();
        }
        let event = project(self.seq, raw);
        if let Some(event) = event {
            self.record_hardware(event);
        }
        let field = self.open.get_or_insert_with(|| new_field(raw.beam));
        set_geometry(field, raw.beam);
        if let Some(event) = event {
            self.seq = self.seq.wrapping_add(1);
            if field.events.len() < MAX_SNES_FIELD_EVENTS {
                field.events.push(event);
            } else {
                field.lost = field.lost.saturating_add(1);
            }
        }
    }

    fn record_hardware(&mut self, event: SnesEvent) {
        let Some(access) = event.access else { return };
        match event.kind {
            SnesEventKind::ApuPort => {
                let smp = matches!(event.target, SnesEventTarget::Cpu { source: SMP, .. });
                let port = usize::from(access.address.to_le_bytes()[0] & 3);
                let slot = 8 * usize::from(smp) + 4 * usize::from(access.write) + port;
                self.port_latest[slot] = Some(event);
            }
            SnesEventKind::CpuIoWrite => match access.address & 0xffff {
                0x4203 => self.math_start[0] = Some(access.value),
                0x4206 => self.math_start[1] = Some(access.value),
                _ => {}
            },
            _ => {}
        }
    }

    #[must_use]
    pub(crate) fn view(&self, cut: Time, at_boundary: bool) -> SnesEventsView {
        let mut fields: Vec<_> = self.finished.iter().cloned().collect();
        if let Some(mut field) = self.open.clone() {
            field.complete = self.aligned && at_boundary;
            fields.push(field);
        }
        SnesEventsView {
            epoch: self.epoch,
            cut,
            fields,
        }
    }
}

fn new_field(beam: EventBeam) -> SnesEventField {
    let mut field = SnesEventField {
        index: beam.field,
        odd: beam.odd,
        interlace: beam.interlace,
        lines: beam.lines,
        dots: 340,
        complete: false,
        events: Vec::new(),
        lost: 0,
    };
    set_geometry(&mut field, beam);
    field
}

fn set_geometry(field: &mut SnesEventField, beam: EventBeam) {
    field.interlace = beam.interlace;
    field.lines = beam.lines;
    field.dots = if beam.interlace && beam.odd && beam.lines == 312 {
        341
    } else {
        340
    };
}

fn project(seq: u64, raw: RasterEvent) -> Option<SnesEvent> {
    let (kind, access) = match raw.kind {
        RasterEventKind::FieldStart | RasterEventKind::FieldTiming | RasterEventKind::Reset => {
            return None;
        }
        RasterEventKind::Ppu(access) => (SnesEventKind::PpuWrite, Some(access)),
        RasterEventKind::Io(access) => (SnesEventKind::CpuIoWrite, Some(access)),
        RasterEventKind::ApuPort(access) => (SnesEventKind::ApuPort, Some(access)),
        RasterEventKind::Dma(access) => {
            let kind = if matches!(
                access.origin,
                EventOrigin::Dma {
                    source: BusSource::Hdma(_),
                    ..
                }
            ) {
                SnesEventKind::Hdma
            } else {
                SnesEventKind::Dma
            };
            (kind, Some(access))
        }
        RasterEventKind::NmiAssert(access) => (SnesEventKind::NmiAssert, access),
        RasterEventKind::NmiAck(access) => (SnesEventKind::NmiAck, Some(access)),
        RasterEventKind::IrqAssert => (SnesEventKind::IrqAssert, None),
        RasterEventKind::IrqAck(access) => (SnesEventKind::IrqAck, Some(access)),
        RasterEventKind::Latch { source, access } => {
            let source = match source {
                LatchSource::Slhv => SnesEventLatch::Slhv,
                LatchSource::Wrio => SnesEventLatch::Wrio,
                LatchSource::External => SnesEventLatch::External,
            };
            (SnesEventKind::CounterLatch(source), access)
        }
    };
    Some(SnesEvent {
        seq,
        at: raw.at,
        line: raw.beam.line,
        dot: raw.beam.dot,
        h_clock: raw.beam.h_clock,
        kind,
        access: access.map(|a| SnesEventAccess {
            address: a.address,
            value: a.value,
            write: a.write,
        }),
        target: access.map_or(SnesEventTarget::Board, target),
    })
}

fn target(access: EventAccess) -> SnesEventTarget {
    match access.origin {
        EventOrigin::Cpu(pc) => SnesEventTarget::Cpu { source: CPU, pc },
        EventOrigin::Smp(pc) => SnesEventTarget::Cpu {
            source: SMP,
            pc: Some(u32::from(pc)),
        },
        EventOrigin::Dma {
            source: source @ (BusSource::Mdma(channel) | BusSource::Hdma(channel)),
            channel: view,
        } => SnesEventTarget::Dma {
            hdma: matches!(source, BusSource::Hdma(_)),
            channel,
            registers: view.map(|snapshot| snapshot.registers),
        },
        EventOrigin::Dma {
            source: BusSource::Cpu,
            ..
        } => SnesEventTarget::Board,
    }
}
