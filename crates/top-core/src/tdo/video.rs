// SPDX-License-Identifier: MPL-2.0
//! Canonical `VID2` video output (`SourceId::TdoClio`), field cut geometry,
//! and preallocated video arenas for `System<Tdo>` (ADR-0026).

use alloc::{boxed::Box, vec};
use core::convert::Infallible;

use top_bus::{
    Observer,
    av::{
        Aperture, AudioSink, Field, FieldCut, FieldInfo, FieldPrefix, FieldWriter, FrameSink,
        Parity, PixelCode, SourceId, SourceLine, SourceSpan, Span, VideoStandard,
    },
};
use top_state::Slot;
use top_time::{TdoStandard, Time};

use super::{
    Tdo, TdoMachine,
    machine::{TABLE, VideoOut},
};
use crate::{
    Inspect, Play, RunOutcome, System,
    exec::{Composition, Execution},
};

/// Preallocated `SourceLine` capacity per 3DO field (PAL odd = 313 lines).
pub const TDO_VIDEO_LINES_CAP: usize = 320;
/// Preallocated `SourceSpan` capacity per 3DO field.
pub const TDO_VIDEO_SPANS_CAP: usize = 1024;
/// Preallocated `PixelCode` capacity per 3DO field (`313 * 944 = 295_472`, ADR-0026).
pub const TDO_VIDEO_CODES_CAP: usize = 313 * 944;

/// Output sink capable of rewinding tentative spans across a debugger stop.
pub trait TdoRetain: FrameSink {
    type Mark: Copy;
    fn mark(&self) -> Self::Mark;
    fn resume(&mut self, mark: Self::Mark);
}

impl TdoRetain for FieldWriter<'_> {
    type Mark = FieldPrefix;

    fn mark(&self) -> FieldPrefix {
        self.prefix()
    }

    fn resume(&mut self, mark: FieldPrefix) {
        FieldWriter::resume(self, mark);
    }
}

impl TdoRetain for () {
    type Mark = ();

    fn mark(&self) {}

    fn resume(&mut self, (): ()) {}
}

/// Preallocated canonical video arenas sized to the ADR-0026 PAL odd field bound.
pub struct TdoVideoArena {
    lines: Box<[SourceLine]>,
    spans: Box<[SourceSpan]>,
    codes: Box<[PixelCode]>,
}

impl TdoVideoArena {
    /// Allocates arenas sized for a complete PAL odd field (`320` lines,
    /// `1024` spans, `295_472` pixel codes).
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(
            TDO_VIDEO_LINES_CAP,
            TDO_VIDEO_SPANS_CAP,
            TDO_VIDEO_CODES_CAP,
        )
    }

    /// Allocates custom-sized arenas (e.g., to verify short-arena incompleteness).
    #[must_use]
    pub fn with_capacity(lines: usize, spans: usize, codes: usize) -> Self {
        Self {
            lines: vec![SourceLine::default(); lines].into_boxed_slice(),
            spans: vec![SourceSpan::default(); spans].into_boxed_slice(),
            codes: vec![PixelCode(0); codes].into_boxed_slice(),
        }
    }

    /// Borrows a fresh `FieldWriter` over these arenas.
    #[must_use]
    pub fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

impl Default for TdoVideoArena {
    fn default() -> Self {
        Self::new()
    }
}

/// Selected field interval on the modeled CLIO field-start cut (ADR-0026).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdoField {
    pub start: Time,
    pub target: Time,
    opened_on_edge: bool,
    parity: Parity,
    standard: VideoStandard,
    retime: u32,
    index: u64,
    video_origin: u64,
    start_cut: Option<FieldCut>,
}

impl TdoField {
    /// Line origin of the first emitted scanline for [`FieldWriter::finish_source`].
    #[must_use]
    pub const fn video_origin(self) -> u64 {
        self.video_origin
    }

    /// Interlaced parity of this field (`Even` or `Odd`).
    #[must_use]
    pub const fn parity(self) -> Parity {
        self.parity
    }

    /// Optional mid-line cut metadata when the field opened inside a scanline.
    #[must_use]
    pub const fn start_cut(self) -> Option<FieldCut> {
        self.start_cut
    }
}

pub(super) struct NoVideo;

impl VideoOut for NoVideo {
    const EMIT: bool = false;

    fn span(&mut self, _: Span, _: &[PixelCode]) {}
}

pub(super) struct SinkOut<'a, F: FrameSink + ?Sized>(pub(super) &'a mut F);

impl<F: FrameSink + ?Sized> VideoOut for SinkOut<'_, F> {
    const EMIT: bool = true;

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.span(span, codes);
    }
}

impl System<Tdo> {
    /// Pure query returning the exclusive tick of the next modeled CLIO field-start cut.
    #[must_use]
    pub fn next_tdo_field_cut(&self) -> Time {
        self.tdo_field().target
    }

    /// Describes the current (complete or partial-line) field up to the next
    /// modeled CLIO field-start cut without mutating machine state.
    #[must_use]
    pub fn tdo_field(&self) -> TdoField {
        let start = self.cut();
        let bus = &self.machine.sys.bus;
        let clio = &bus.clio;
        let tb = bus.timebase;
        let dot_period = bus.dot_period;
        let line_ticks = u64::from(tb.line());
        let dot_epoch = bus.board.dot_epoch;
        let standard = match tb.standard() {
            TdoStandard::Ntsc => VideoStandard::Ntsc,
            TdoStandard::Pal => VideoStandard::Pal,
        };

        let at_cold_origin =
            !clio.dot_emitted() && clio.vcnt() == 0 && clio.hcnt() == 0 && start.edge == dot_epoch;
        let at_field_wrap = clio.dot_emitted()
            && clio.vcnt() + 1 == clio.field_lines()
            && clio.hcnt() + 1 == clio.line_dots()
            && dot_epoch.saturating_add(dot_period) == start.edge;

        if at_cold_origin || at_field_wrap {
            let odd = if at_field_wrap {
                !clio.f0_odd()
            } else {
                clio.f0_odd()
            };
            let lines = u64::from(clio.standard().field_lines(odd));
            let index = if at_field_wrap {
                clio.field_index().saturating_add(1)
            } else {
                clio.field_index()
            };
            return TdoField {
                start,
                target: Time::tdo(start.edge.saturating_add(lines.saturating_mul(line_ticks))),
                opened_on_edge: true,
                parity: parity_from_odd(odd),
                standard,
                retime: clio.raster_retime(),
                index,
                video_origin: start.edge,
                start_cut: None,
            };
        }

        self.partial_tdo_field(start, standard)
    }

    fn partial_tdo_field(&self, start: Time, standard: VideoStandard) -> TdoField {
        let bus = &self.machine.sys.bus;
        let clio = &bus.clio;
        let tb = bus.timebase;
        let dot_period = bus.dot_period;
        let line_ticks = u64::from(tb.line());
        let dot_epoch = bus.board.dot_epoch;
        let at_line_wrap = clio.dot_emitted()
            && clio.hcnt() + 1 == clio.line_dots()
            && dot_epoch.saturating_add(dot_period) == start.edge;
        let (target, video_origin, cut) = if at_line_wrap {
            let next_raster = clio.vcnt() + 1;
            let remaining = u64::from(clio.field_lines().saturating_sub(next_raster));
            (
                Time::tdo(
                    start
                        .edge
                        .saturating_add(remaining.saturating_mul(line_ticks)),
                ),
                start.edge,
                FieldCut {
                    raster: next_raster,
                    offset: 0,
                    line_ticks,
                },
            )
        } else {
            let line_origin = dot_epoch.saturating_sub(u64::from(clio.hcnt()) * dot_period);
            let offset_u64 = start.edge.saturating_sub(line_origin).min(line_ticks);
            let remaining = u64::from(clio.field_lines().saturating_sub(clio.vcnt()));
            let origin = if clio.dot_emitted() && clio.hcnt() + 1 == clio.line_dots() {
                dot_epoch.saturating_add(dot_period)
            } else {
                line_origin
            };
            (
                Time::tdo(line_origin.saturating_add(remaining.saturating_mul(line_ticks))),
                origin,
                FieldCut {
                    raster: clio.vcnt(),
                    offset: offset_u64,
                    line_ticks,
                },
            )
        };
        TdoField {
            start,
            target,
            opened_on_edge: false,
            parity: parity_from_odd(clio.f0_odd()),
            standard,
            retime: clio.raster_retime(),
            index: clio.field_index(),
            video_origin,
            start_cut: Some(cut),
        }
    }

    /// Produces canonical [`FieldInfo`] once the machine has reached `field.target`.
    #[must_use]
    pub fn tdo_field_info(&self, field: TdoField) -> Option<FieldInfo> {
        if self.cut() != field.target {
            return None;
        }
        let bus = &self.machine.sys.bus;
        let clio = &bus.clio;
        let ended_on_edge = clio.dot_emitted()
            && clio.vcnt() + 1 == clio.field_lines()
            && clio.hcnt() + 1 == clio.line_dots()
            && bus.board.dot_epoch.saturating_add(bus.dot_period) == field.target.edge;
        Some(FieldInfo {
            index: field.index,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: field.standard,
            start: field.start.edge,
            end: field.target.edge,
            parity: field.parity,
            aligned: field.opened_on_edge && ended_on_edge && clio.raster_retime() == field.retime,
            start_cut: field.start_cut,
        })
    }

    /// Finalizes a captured [`FieldWriter`] at `field.target` into a canonical
    /// `SourceId::TdoClio` [`Field`] suitable for `VID2` hashing and host presentation.
    #[must_use]
    pub fn finish_tdo_field<'a>(
        &self,
        field: TdoField,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        let info = self.tdo_field_info(field)?;
        Some(writer.finish_source(info, SourceId::TdoClio, field.video_origin))
    }

    /// Advances in `Play` mode to `target`, emitting canonical tagged
    /// `SourceId::TdoClio` RGB888 spans (ADR-0030) into `video`.
    pub fn run_tdo_until_video(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        self.run_tdo_video_with_tap(target, recovery, video, &mut ())
    }

    fn run_tdo_video_with_tap(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        tap: &mut impl super::debug::Tap,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Tdo::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        self.machine.begin_provisional();
        let mut exec = Play;
        let mut run = Execution::new_reference(&mut exec, target, &TABLE);
        let reached = self
            .machine
            .sys
            .run_loop(&mut run, from.edge, &mut SinkOut(video), tap);
        self.machine.set_cut(Time::tdo(reached));
        RunOutcome::Reached(target)
    }

    /// Advances one Play interval and captures video and indexed PCM from the
    /// same execution. The exclusive target applies to both streams.
    pub fn run_tdo_until_av(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        self.run_tdo_av_with_tap(target, recovery, video, audio, &mut ())
    }

    /// Advances one interval and captures A/V and passive guest diagnostics
    /// from the same execution. The probe never stops the scheduler.
    pub fn run_tdo_until_av_with_faults(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        faults: &mut super::TdoFaultProbe,
    ) -> RunOutcome<Infallible> {
        self.run_tdo_av_with_tap(target, recovery, video, audio, faults)
    }

    pub(super) fn run_tdo_av_with_tap(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        tap: &mut impl super::debug::Tap,
    ) -> RunOutcome<Infallible> {
        let bus = &mut self.machine.sys.bus;
        bus.pcm.arm(bus.audio.output_index);
        let outcome = self.run_tdo_video_with_tap(target, recovery, video, tap);
        self.machine
            .sys
            .bus
            .pcm
            .finish(matches!(outcome, RunOutcome::Reached(_)), audio);
        outcome
    }

    /// Advances the remaining interval of `field` in `Play` mode, emitting
    /// canonical `SourceId::TdoClio` spans into `video`.
    pub fn run_tdo_field(
        &mut self,
        field: TdoField,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        if self.cut().edge < field.start.edge {
            return RunOutcome::InvalidTarget;
        }
        self.run_tdo_until_video(field.target, recovery, video)
    }

    /// Advances under a non-stopping [`Inspect`] observer to `target` while
    /// emitting canonical `SourceId::TdoClio` spans into `video`.
    pub fn run_tdo_observed_with_video<O: Observer>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<O::Reason> {
        let from = self.cut();
        if Tdo::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        self.machine.begin_provisional();
        let table = Tdo::table(inspect.table);
        let mut run = Execution::new_reference(inspect, target, table);
        self.machine.sys.run_with_video(&mut run, from.edge, video);
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }
}

const fn parity_from_odd(odd: bool) -> Parity {
    if odd { Parity::Odd } else { Parity::Even }
}
