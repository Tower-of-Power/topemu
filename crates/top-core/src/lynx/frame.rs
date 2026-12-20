// SPDX-License-Identifier: MPL-2.0
use top_bus::av::{Aperture, AudioSink, FieldCut, FieldInfo, Parity, PcmBatch, VideoStandard};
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
            Some(cut) => self.start.edge.saturating_sub(u64::from(cut.offset)),
            None => self.start.edge,
        }
    }
}

impl System<Lynx> {
    #[must_use]
    pub fn next_frame_cut(&self) -> Time {
        self.lynx_field().target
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
                        offset,
                        line_ticks,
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
    /// retained PCM suffix. The audio hardware attaches to this grid in #400.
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
        let from = self.cut();
        let outcome = self.run_until(&mut Play, target, recovery);
        if matches!(outcome, RunOutcome::Reached(_)) {
            publish_pcm(from.edge, target.edge, sink);
        }
        outcome
    }
}

pub(super) fn publish_pcm(from: u64, to: u64, sink: &mut impl AudioSink) {
    // Closures at the horizon belong to the next interval. The result
    // fits in u64 even when the intermediate tick multiplication does not.
    let index = |cut: u64| {
        u64::try_from((u128::from(cut) * 3).saturating_sub(1) / 1000)
            .expect("PCM index fits in u64")
    };
    let mut first = index(from);
    let end = index(to);
    let silence = [[0; 2]; 256];
    while first < end {
        let count = usize::try_from((end - first).min(256)).expect("one PCM batch");
        sink.push(PcmBatch {
            first,
            rate: 48_000,
            frames: &silence[..count],
        });
        first += count as u64;
    }
}
