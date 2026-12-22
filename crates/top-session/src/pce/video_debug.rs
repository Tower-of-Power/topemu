// SPDX-License-Identifier: MPL-2.0
//! Video snapshots and the per-line raster log of a PC Engine session (#597).
//!
//! Snapshots read the core's inspection views and change nothing. The log is
//! built from the board's observation facts: `Raster` opens a field, `VdcLine`
//! opens a line for one VDC, and the status, bus and DMA facts that follow
//! belong to that line until the next one.

use alloc::{boxed::Box, vec::Vec};

use top_core::{
    Event, System,
    pce::{Pce, PceFact, PceObservation, VideoOwner},
};
use top_host_api::{
    DebugError, PceRasterField, PceRasterLine, PceRasterLog, PceVideoBeam, PceVideoDebug,
    PceVpcRegisters,
};
use top_time::PceTimebase as Grid;

/// VDC status bit of the raster compare interrupt.
const STATUS_RASTER: u8 = 1 << 2;

pub(super) fn snapshot(system: &System<Pce>, chip: u8) -> Result<PceVideoDebug, DebugError> {
    let view = system
        .pce_vdc(usize::from(chip))
        .ok_or(DebugError::InvalidTarget)?;
    let raster = view.raster;
    Ok(PceVideoDebug {
        chip,
        chips: if system.pce_vdc(1).is_some() { 2 } else { 1 },
        registers: view.registers,
        selected_register: view.selected,
        status: view.status,
        vram: Box::from(view.vram),
        satb: Box::from(view.satb),
        palette: Box::from(view.palette),
        vce_control: view.vce_control,
        palette_address: view.palette_address,
        beam: PceVideoBeam {
            field: raster.field,
            line: raster.beam.line,
            h: raster.beam.h,
            relative_line: raster.beam.relative_line,
            vertical_display: raster.beam.vertical_display,
            burst: raster.burst,
            divider: raster.divider,
            frame_lines: raster.frame_lines,
        },
        vpc: system.pce_vpc().map(|vpc| PceVpcRegisters {
            widths: vpc.widths,
            priority: vpc.priority,
            st_target: vpc.st_target,
            next_x: vpc.next_x,
        }),
    })
}

#[derive(Clone, Default)]
struct Recording {
    previous: Option<PceRasterField>,
    current: PceRasterField,
    /// The VCE line and reference time of the last `Raster` fact.
    line: u16,
    line_start: u64,
}

/// `None` while the log is off.
#[derive(Clone, Default)]
pub(super) struct RasterCapture(Option<Box<Recording>>);

impl RasterCapture {
    pub(super) const fn recording(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn set(&mut self, enabled: bool) {
        if enabled != self.recording() {
            self.0 = enabled.then(Box::default);
        }
    }

    pub(super) fn clear(&mut self) {
        if let Some(recording) = &mut self.0 {
            **recording = Recording::default();
        }
    }

    pub(super) fn log(&self) -> Option<PceRasterLog> {
        let recording = self.0.as_ref()?;
        let fields: Vec<_> = recording
            .previous
            .iter()
            .chain(Some(&recording.current))
            .filter(|field| !field.lines[0].is_empty())
            .cloned()
            .collect();
        Some(PceRasterLog { fields })
    }

    pub(super) fn event(&mut self, event: &Event) {
        let Some(recording) = &mut self.0 else {
            return;
        };
        let Event::Pce(PceObservation { at, fact }) = *event else {
            return;
        };
        match fact {
            PceFact::Raster { field, line } => {
                if field != recording.current.field {
                    let done = core::mem::take(&mut recording.current);
                    recording.previous = (!done.lines[0].is_empty()).then_some(done);
                    recording.current.field = field;
                }
                recording.line = line;
                recording.line_start = at.edge;
            }
            PceFact::VdcLine { chip, line } => {
                let row = PceRasterLine {
                    line: recording.line,
                    rcr: line.rcr,
                    cr: line.cr,
                    bxr: line.bxr,
                    byr: line.byr,
                    relative_line: line.relative,
                    display: line.display,
                    burst: line.burst,
                    ..PceRasterLine::default()
                };
                if let Some(lines) = recording.current.lines.get_mut(usize::from(chip)) {
                    lines.push(row);
                }
            }
            PceFact::VideoStatus(status) => recording.status(0, status, at.edge),
            PceFact::VideoStatus1(status) => recording.status(1, status, at.edge),
            PceFact::VideoBus {
                owner,
                write: true,
                storage: Some(id),
                ..
            } => {
                let chip = usize::from(id.path == *b"VDC1");
                let Some(row) = recording.current.lines[chip].last_mut() else {
                    return;
                };
                let count = match owner {
                    VideoOwner::SatbDma => &mut row.satb_words,
                    VideoOwner::VramDma => &mut row.vram_dma_words,
                    VideoOwner::CpuPort => &mut row.cpu_words,
                    VideoOwner::Display => return,
                };
                *count = count.saturating_add(1);
            }
            _ => {}
        }
    }
}

impl Recording {
    fn status(&mut self, chip: usize, status: u8, at: u64) {
        let Some(row) = self.current.lines[chip].last_mut() else {
            return;
        };
        row.status |= status;
        if status & STATUS_RASTER != 0 {
            row.rcr_dot = u16::try_from(at.saturating_sub(self.line_start) / Grid::MASTER).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::{Time, pce::VdcLine};

    fn event(at: u64, fact: PceFact) -> Event {
        Event::Pce(PceObservation {
            at: Time::pce(at),
            fact,
        })
    }

    #[test]
    fn status_bits_and_the_compare_dot_belong_to_their_line() {
        let mut capture = RasterCapture::default();
        capture.set(true);
        capture.event(&event(0, PceFact::Raster { field: 1, line: 3 }));
        capture.event(&event(
            0,
            PceFact::VdcLine {
                chip: 0,
                line: VdcLine {
                    rcr: 0x43,
                    ..VdcLine::default()
                },
            },
        ));
        capture.event(&event(
            100 * Grid::MASTER,
            PceFact::VideoStatus(STATUS_RASTER),
        ));
        let log = capture.log().unwrap();
        let row = log.fields[0].lines[0][0];
        assert_eq!((row.line, row.rcr, row.status), (3, 0x43, STATUS_RASTER));
        assert_eq!(row.rcr_dot, Some(100));
        capture.set(false);
        assert!(capture.log().is_none());
    }
}
