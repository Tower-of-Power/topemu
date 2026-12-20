// SPDX-License-Identifier: MPL-2.0
use top_bus::av::{Aperture, AudioSink, FieldCut, FieldInfo, Parity, VideoStandard};
use top_state::Slot;
use top_time::Time;

use super::{Lynx, Machine};
use crate::{Play, RunOutcome, System};

pub const FIELD_MAX: u64 = 400_000;

/// The target selected once for this field. Retain the same value across
/// debugger stops and pass its target to the next run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LynxField {
    pub start: Time,
    pub target: Time,
    predicted: bool,
    opened_on_edge: bool,
    retime: u64,
    index: u64,
    start_cut: Option<FieldCut>,
}

impl LynxField {
    pub(super) fn video_origin(self) -> u64 {
        match self.start_cut {
            Some(cut) => self.start.edge.saturating_sub(cut.offset),
            None => self.start.edge,
        }
    }
}

impl System<Lynx> {
    #[must_use]
    pub fn next_frame_cut(&self) -> Time {
        self.lynx_field().target
    }

    /// Index of the next 48 kHz sample on the machine's grid.
    #[must_use]
    pub const fn lynx_pcm_index(&self) -> u64 {
        self.machine.sys.bus.mixer.index()
    }

    /// Period of the steady, reloading Timer 0 -> Timer 2 field chain.
    #[must_use]
    pub fn lynx_steady_field_ticks(&self) -> Option<u64> {
        let mikey = &self.machine.sys.bus.mikey;
        let read = |reg| mikey.read(reg, false, false);
        let horizontal = read(1) & 0x1f;
        let vertical = read(9) & 0x1f;
        if !(0x18..0x1f).contains(&horizontal) || vertical != 0x1f {
            return None;
        }
        let ticks = (u64::from(read(0)) + 1) * (16 << (horizontal & 7)) * (u64::from(read(8)) + 1);
        (ticks <= FIELD_MAX).then_some(ticks)
    }

    /// Predict once, assuming no additional guest register writes.
    #[must_use]
    pub fn lynx_field(&self) -> LynxField {
        let start = self.cut();
        let bus = &self.machine.sys.bus;
        let mut mikey = bus.mikey;
        let opened_on_edge = bus.mikey.predict_field(1) == Some(0);
        mikey.tick_timers();
        let limit = FIELD_MAX.min((u64::MAX - 1) - start.edge);
        let predicted = mikey.predict_field(limit).map(|offset| offset + 1);
        LynxField {
            start,
            target: Time::lynx(start.edge + predicted.unwrap_or(limit)),
            predicted: predicted.is_some(),
            opened_on_edge,
            retime: bus.board.retime,
            index: bus.board.fields,
            start_cut: if opened_on_edge {
                None
            } else {
                bus.mikey
                    .visible_cut()
                    .map(|(raster, offset, line_ticks)| FieldCut {
                        raster: u16::from(raster),
                        offset: u64::from(offset),
                        line_ticks: u64::from(line_ticks),
                    })
            },
        }
    }

    /// Complete a field after running to its retained target.
    #[must_use]
    pub fn lynx_field_info(&self, field: LynxField) -> Option<FieldInfo> {
        (self.cut() == field.target).then(|| {
            let bus = &self.machine.sys.bus;
            FieldInfo {
                index: field.index,
                complete: true,
                aperture: Aperture::FullRaster,
                standard: VideoStandard::Ntsc,
                start: field.start.edge,
                end: field.target.edge,
                parity: Parity::Progressive,
                aligned: field.predicted
                    && field.opened_on_edge
                    && bus.board.retime == field.retime
                    && bus.mikey.predict_field(1) == Some(0),
                start_cut: field.start_cut,
            }
        })
    }

    /// Advance the remaining portion of a selected field and publish its
    /// retained 48 kHz PCM suffix.
    pub fn run_lynx_field(
        &mut self,
        field: LynxField,
        recovery: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<core::convert::Infallible> {
        if self.cut().edge < field.start.edge {
            return RunOutcome::InvalidTarget;
        }
        self.run_lynx_with_audio(field.target, recovery, sink)
    }

    pub fn run_lynx_with_audio(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<core::convert::Infallible> {
        let first = self.machine.sys.bus.mixer.index();
        self.machine.sys.bus.pcm.arm(first);
        let outcome = self.run_until(&mut Play, target, recovery);
        let keep = matches!(outcome, RunOutcome::Reached(_));
        self.machine.sys.bus.pcm.finish(keep, sink);
        outcome
    }
}
