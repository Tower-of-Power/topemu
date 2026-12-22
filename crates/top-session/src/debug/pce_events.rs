// SPDX-License-Identifier: MPL-2.0
//! PC Engine line × dot event capture (#603).
//!
//! One more consumer of the retained capture facts: it sees no withdrawn pass,
//! so it keeps no rewind journal. A load or rewind empties it.

use alloc::{boxed::Box, sync::Arc, vec::Vec};

use top_core::pce::{PceAddress, PceFact, PceObservation, TransferPhase, VideoOwner};
use top_host_api::{
    MAX_PCE_FIELD_EVENTS, PceEvent, PceEventChip, PceEventField, PceEventKind, PceEventsView,
};
use top_time::PceTimebase as Grid;

#[derive(Default)]
struct Field {
    index: u64,
    /// The capture saw this field's line 0.
    whole: bool,
    lost: u32,
    events: Vec<PceEvent>,
}

impl Field {
    fn view(&self, events: Arc<Vec<PceEvent>>, closed: bool) -> PceEventField {
        PceEventField {
            index: self.index,
            complete: closed && self.whole,
            lost: self.lost,
            events,
        }
    }
}

#[derive(Default)]
struct Recording {
    previous: Option<PceEventField>,
    current: Field,
    /// Line and reference time of the last `Raster` fact. `None` until one.
    line: Option<(u16, u64)>,
    pc: Option<u16>,
}

/// Off until the debugger asks for it.
#[derive(Default)]
pub(crate) struct EventCapture {
    recording: Option<Box<Recording>>,
    epoch: u64,
}

impl EventCapture {
    pub(crate) const fn recording(&self) -> bool {
        self.recording.is_some()
    }

    pub(crate) fn set(&mut self, enabled: bool) {
        if enabled != self.recording() {
            self.recording = enabled.then(Box::default);
            self.epoch += 1;
        }
    }

    pub(crate) fn clear(&mut self) {
        if let Some(recording) = &mut self.recording {
            **recording = Recording::default();
            self.epoch += 1;
        }
    }

    pub(crate) fn view(&self, supergrafx: bool) -> Option<PceEventsView> {
        let recording = self.recording.as_ref()?;
        let current = (!recording.current.events.is_empty()).then(|| {
            let events = Arc::new(recording.current.events.clone());
            recording.current.view(events, false)
        });
        Some(PceEventsView {
            epoch: self.epoch,
            supergrafx,
            fields: recording.previous.iter().cloned().chain(current).collect(),
        })
    }

    pub(crate) fn observe(&mut self, PceObservation { at, fact }: PceObservation) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let kind = match fact {
            PceFact::Raster { field, line } => {
                recording.raster(field, line, at.edge);
                return;
            }
            PceFact::InstructionStart { cpu, .. } => {
                recording.pc = Some(cpu.pc);
                return;
            }
            PceFact::Transfer {
                address,
                write: true,
                phase: TransferPhase::Strobe { data, .. },
                ..
            } => match port_write(address, data) {
                Some(kind) => kind,
                None => return,
            },
            PceFact::VideoStatus(status) => PceEventKind::VdcStatus { chip: 0, status },
            PceFact::VideoStatus1(status) => PceEventKind::VdcStatus { chip: 1, status },
            PceFact::IrqPins { levels, changed } => PceEventKind::IrqLine {
                mask: changed,
                asserted: levels & changed != 0,
            },
            PceFact::IrqTimer(asserted) => PceEventKind::TimerIrq { asserted },
            PceFact::Handler { vector, pc } => PceEventKind::Handler { vector, target: pc },
            PceFact::VideoBus {
                owner: owner @ (VideoOwner::SatbDma | VideoOwner::VramDma),
                address,
                word,
                write: true,
                storage,
            } => PceEventKind::VideoDma {
                chip: storage.map(|id| u8::from(id.path == *b"VDC1")),
                satb: owner == VideoOwner::SatbDma,
                address,
                word,
            },
            // The ADPCM port is the only deferred storage write on the board.
            PceFact::StorageWrite { storage, data } => PceEventKind::AdpcmWrite {
                address: u16::try_from(storage.offset).unwrap_or_default(),
                data,
            },
            PceFact::CdSector { lba, audio } => PceEventKind::CdSector { lba, audio },
            PceFact::AdpcmNibble { address, nibble } => {
                PceEventKind::AdpcmNibble { address, nibble }
            }
            _ => return,
        };
        recording.push(at.edge, kind);
    }
}

impl Recording {
    fn raster(&mut self, field: u64, line: u16, at: u64) {
        if self.line.is_none() {
            // The field the capture starts in, which may be field 0.
            self.current.index = field;
            self.current.whole = line == 0;
        } else if field != self.current.index {
            let mut done = core::mem::take(&mut self.current);
            // A capture that started at this boundary has no earlier field.
            let events = Arc::new(core::mem::take(&mut done.events));
            self.previous = (!events.is_empty()).then(|| done.view(events, true));
            self.current.index = field;
            self.current.whole = line == 0;
        }
        self.line = Some((line, at));
    }

    fn push(&mut self, at: u64, kind: PceEventKind) {
        let Some((line, start)) = self.line else {
            return;
        };
        if self.current.events.len() == MAX_PCE_FIELD_EVENTS {
            self.current.lost = self.current.lost.saturating_add(1);
            return;
        }
        let h = at.saturating_sub(start) / Grid::MASTER;
        self.current.events.push(PceEvent {
            line,
            h: u16::try_from(h).unwrap_or(u16::MAX),
            pc: self.pc,
            kind,
        });
    }
}

const fn port_write(address: PceAddress, value: u8) -> Option<PceEventKind> {
    let (chip, port, st) = match address {
        PceAddress::St(port) => (PceEventChip::Vdc, port, true),
        PceAddress::Mapped { physical, .. } => {
            let low = physical.to_le_bytes()[0];
            match physical {
                0x1f_e000..=0x1f_e3ff => (PceEventChip::Vdc, low & 31, false),
                0x1f_e400..=0x1f_e7ff => (PceEventChip::Vce, low & 7, false),
                0x1f_e800..=0x1f_ebff => (PceEventChip::Psg, low & 15, false),
                _ => return None,
            }
        }
    };
    Some(PceEventKind::Write {
        chip,
        port,
        st,
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::Time;

    fn observation(at: u64, fact: PceFact) -> PceObservation {
        PceObservation {
            at: Time::pce(at),
            fact,
        }
    }

    #[test]
    fn events_take_their_line_and_master_clock_and_close_with_the_field() {
        let mut capture = EventCapture::default();
        capture.set(true);
        // Ignored: no line is known yet.
        capture.observe(observation(0, PceFact::VideoStatus(4)));
        capture.observe(observation(0, PceFact::Raster { field: 1, line: 0 }));
        capture.observe(observation(
            7 * Grid::MASTER,
            PceFact::CdSector {
                lba: 9,
                audio: false,
            },
        ));
        capture.observe(observation(
            100 * Grid::MASTER,
            PceFact::Raster { field: 2, line: 0 },
        ));
        let view = capture.view(false).unwrap();
        assert_eq!(view.fields.len(), 1);
        assert!(view.fields[0].complete);
        assert_eq!(view.fields[0].events.len(), 1);
        assert_eq!(view.fields[0].events[0].h, 7);
        capture.clear();
        assert!(capture.view(false).unwrap().fields.is_empty());
        capture.set(false);
        assert!(capture.view(false).is_none());
    }

    #[test]
    fn io_page_writes_name_their_chip() {
        let write = |physical| {
            port_write(
                PceAddress::Mapped {
                    logical: 0,
                    physical,
                },
                1,
            )
        };
        assert!(matches!(
            write(0x1f_e402),
            Some(PceEventKind::Write {
                chip: PceEventChip::Vce,
                port: 2,
                ..
            })
        ));
        assert_eq!(write(0x1f_0000), None);
    }
}
