// SPDX-License-Identifier: MPL-2.0
//! SNES VID2 field prediction, A/V prefix staging, incomplete mid-field File
//! restore reporting, and integer-only 512-wide presentation (ADR-0028 §5).

use alloc::{boxed::Box, vec, vec::Vec};
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldPrefix, FieldWriter, FrameSink, Parity, PixelCode,
    SourceLine, SourceSpan, Span, VideoStandard, audio_digest,
};
use top_sppu::{
    LayerMask, PixelAspectRatio, SNES_HIRES_PIXEL_ASPECT_RATIO, SNES_MAX_INTERLACED_HEIGHT,
    SNES_PIXEL_ASPECT_RATIO, SNES_PRESENT_WIDTH, expand_span_to_row_512,
};
use top_time::{DomainId, SnesTimebase, Time};

use super::{
    DebugObserver, DebugRequest, FaultProbe, SNES_VIDEO_SOURCE, Snes, SnesDebugExt, SnesSample,
    StopOutcome,
    machine::BusBeat,
    scheduler::{run_inner, run_play_fast},
};
use crate::System;
use top_sdsp::SampleStems;
use top_spc700::Cycle as SpcCycle;

/// Maximum predicted field span in NTSC master clocks (`358,732 + 1,364`, ADR-0028 §5).
const NTSC_FIELD_CAP: u64 = 360_096;
/// Maximum predicted field span in PAL master clocks (`426,932 + 1,368`, ADR-0028 §5).
const PAL_FIELD_CAP: u64 = 428_300;

/// Preallocated `SourceLine` capacity per SNES field (up to 239 visible lines + margin).
pub const SNES_VIDEO_LINES_CAP: usize = 256;
/// Preallocated `SourceSpan` capacity per SNES field (covers mid-line width/blanking splits).
pub const SNES_VIDEO_SPANS_CAP: usize = 2048;
/// Preallocated `PixelCode` capacity per SNES field (`240 * 512` hires samples).
pub const SNES_VIDEO_CODES_CAP: usize = 240 * SNES_PRESENT_WIDTH;

/// Predicted physical SNES field interval anchored at a canonical cut (ADR-0028 §5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent field geometry and completeness flags.
pub struct SnesField {
    pub start: Time,
    pub target: Time,
    pub index: u64,
    pub parity: Parity,
    pub standard: VideoStandard,
    pub overscan: bool,
    pub opened_on_edge: bool,
    pub predicted: bool,
    pub complete: bool,
    pub start_cut: Option<FieldCut>,
}

/// Immutable A/V staging anchor captured at a canonical cut for internal
/// stop/replay or rewind without re-emitting accepted prefix data (ADR-0028 §5).
#[derive(Clone, Copy)]
pub struct SnesAvPrefix {
    pub field: SnesField,
    pub video: FieldPrefix,
    pub first_line_origin: Option<u64>,
    pub audio_len: usize,
    pub cut: Time,
    pub spanned_reset: bool,
}

/// Finalized SNES video field and canonical 48 kHz audio interval with integer
/// presentation aspect metadata. Incomplete fields omit canonical digests.
pub struct SnesPublishedField<'a> {
    pub video: Field<'a>,
    pub audio: &'a [SnesSample],
    pub audio_complete: bool,
    pub video_digest: Option<u64>,
    pub audio_digest: Option<u64>,
    pub overscan: bool,
    pub interlaced: bool,
    pub pixel_aspect: PixelAspectRatio,
    pub buffer_pixel_aspect: PixelAspectRatio,
}

/// Integer presentation metadata returned by [`SnesPresentBuffer::present_field`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesPresentationInfo {
    pub width: u16,
    pub height: u16,
    pub visible_lines: u16,
    pub parity: Parity,
    pub interlaced: bool,
    pub overscan: bool,
    pub pixel_aspect: PixelAspectRatio,
    pub buffer_pixel_aspect: PixelAspectRatio,
}

/// Integer-only 512-wide RGB8 presentation buffer supporting mixed 256/512
/// scanlines, progressive row doubling, and interlaced parity-preserving weave
/// (spec §7, ADR-0028 §5).
pub struct SnesPresentBuffer {
    rows: Box<[[[u8; 3]; SNES_PRESENT_WIDTH]]>,
}

impl Default for SnesPresentBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl SnesPresentBuffer {
    /// Allocate a zero-filled `512 x 478` RGB8 presentation buffer.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rows: vec![[[0u8; 3]; SNES_PRESENT_WIDTH]; SNES_MAX_INTERLACED_HEIGHT]
                .into_boxed_slice(),
        }
    }

    /// Clear all presentation rows to black.
    pub fn clear(&mut self) {
        for row in &mut self.rows {
            row.fill([0, 0, 0]);
        }
    }

    /// Read one presented `512`-sample RGB8 row (`0..478`).
    #[must_use]
    pub fn row(&self, y: usize) -> Option<&[[u8; 3]; SNES_PRESENT_WIDTH]> {
        self.rows.get(y)
    }

    /// Expand a published VID2 [`Field`] into the `512`-wide buffer using
    /// integer-only LUT conversion and span expansion.
    ///
    /// Progressive fields double each visible scanline `V` (`1..=224` or
    /// `1..=239`) into rows `2*(V-1)` and `2*(V-1)+1`. Interlaced fields write
    /// only their own parity rows (`Even` -> `2*(V-1)`, `Odd` -> `2*(V-1)+1`),
    /// preserving the opposite field's rows intact.
    ///
    /// # Panics
    /// Never panics by construction; all line, span, and code slices are
    /// bounds-checked before indexing.
    #[must_use]
    pub fn present_field(&mut self, field: &Field<'_>, overscan: bool) -> SnesPresentationInfo {
        let visible_lines: u16 = if overscan { 239 } else { 224 };
        let mut scratch = [0u32; SNES_PRESENT_WIDTH];

        for (line_idx, line) in field.lines.iter().enumerate() {
            if line.raster == 0 || line.raster > visible_lines {
                continue;
            }
            let mut row = [[0u8; 3]; SNES_PRESENT_WIDTH];
            let Some(first_span) = usize::try_from(line.first_span).ok() else {
                continue;
            };
            let Some(span_count) = usize::try_from(line.span_count).ok() else {
                continue;
            };
            let end_span = first_span.saturating_add(span_count);
            let Some(spans) = field.spans.get(first_span..end_span) else {
                continue;
            };
            // `FieldWriter::finish_source` rebases line 0's spans to its scanline
            // start (`92` for a full line); subsequent lines start at active clock 92.
            let line_clock_bias: u32 = if line_idx == 0 { 0 } else { 92 };
            for span in spans {
                let (Ok(start), Ok(period)) =
                    (u32::try_from(span.start), u32::try_from(span.period))
                else {
                    continue;
                };
                let Some(first_code) = usize::try_from(span.first).ok() else {
                    continue;
                };
                let count = usize::from(span.count);
                let end_code = first_code.saturating_add(count);
                let Some(codes) = field.codes.get(first_code..end_code) else {
                    continue;
                };
                let copy_len = codes.len().min(scratch.len());
                for (dst, src) in scratch[..copy_len].iter_mut().zip(&codes[..copy_len]) {
                    *dst = src.0;
                }
                expand_span_to_row_512(
                    &mut row,
                    start.saturating_add(line_clock_bias),
                    period,
                    &scratch[..copy_len],
                );
            }
            let base_y = usize::from(line.raster - 1) * 2;
            match field.info.parity {
                Parity::Progressive => {
                    if let Some(dst) = self.rows.get_mut(base_y) {
                        *dst = row;
                    }
                    if let Some(dst) = self.rows.get_mut(base_y + 1) {
                        *dst = row;
                    }
                }
                Parity::Even => {
                    if let Some(dst) = self.rows.get_mut(base_y) {
                        *dst = row;
                    }
                }
                Parity::Odd => {
                    if let Some(dst) = self.rows.get_mut(base_y + 1) {
                        *dst = row;
                    }
                }
            }
        }

        let interlaced = field.info.parity != Parity::Progressive;
        SnesPresentationInfo {
            width: 512,
            height: visible_lines * 2,
            visible_lines,
            parity: field.info.parity,
            interlaced,
            overscan,
            pixel_aspect: SNES_PIXEL_ASPECT_RATIO,
            buffer_pixel_aspect: SNES_HIRES_PIXEL_ASPECT_RATIO,
        }
    }

    /// Presentation-only variant of [`Self::present_field`] applying a debugger
    /// [`LayerMask`] to main/sub `BG1..BG4` and `OBJ` visibility.
    ///
    /// When `mask.is_all()`, this delegates immediately to [`Self::present_field`]
    /// with zero extra cost. When any layer is hidden, visible rows are recomposed
    /// side-effect-free from `sys`'s PPU registers and RAM without ever modifying
    /// emulation state, savestates, or canonical `VID2` digests.
    ///
    /// # Panics
    /// Never panics by construction; all row indices are bounds-checked.
    #[must_use]
    pub fn present_field_with_layer_mask(
        &mut self,
        field: &Field<'_>,
        overscan: bool,
        mask: LayerMask,
        sys: &System<Snes>,
    ) -> SnesPresentationInfo {
        if mask.is_all() {
            return self.present_field(field, overscan);
        }
        let visible_lines: u16 = if overscan { 239 } else { 224 };
        let mut row = [[0u8; 3]; SNES_PRESENT_WIDTH];
        for line_y in 1..=visible_lines {
            sys.snes_render_masked_line(line_y, mask, &mut row);
            let base_y = usize::from(line_y - 1) * 2;
            match field.info.parity {
                Parity::Progressive => {
                    if let Some(dst) = self.rows.get_mut(base_y) {
                        *dst = row;
                    }
                    if let Some(dst) = self.rows.get_mut(base_y + 1) {
                        *dst = row;
                    }
                }
                Parity::Even => {
                    if let Some(dst) = self.rows.get_mut(base_y) {
                        *dst = row;
                    }
                }
                Parity::Odd => {
                    if let Some(dst) = self.rows.get_mut(base_y + 1) {
                        *dst = row;
                    }
                }
            }
        }
        let interlaced = field.info.parity != Parity::Progressive;
        SnesPresentationInfo {
            width: 512,
            height: visible_lines * 2,
            visible_lines,
            parity: field.info.parity,
            interlaced,
            overscan,
            pixel_aspect: SNES_PIXEL_ASPECT_RATIO,
            buffer_pixel_aspect: SNES_HIRES_PIXEL_ASPECT_RATIO,
        }
    }
}

/// Session-side A/V prefix staging arena for SNES field publication, internal
/// stop/replay continuation, and incomplete mid-field external `File` restores
/// (ADR-0028 §5).
pub struct SnesAvStage {
    lines: Box<[SourceLine]>,
    spans: Box<[SourceSpan]>,
    codes: Box<[PixelCode]>,
    pcm: Vec<SnesSample>,
    pcm_stereo: Vec<[i16; 2]>,
    field: Option<SnesField>,
    video_prefix: FieldPrefix,
    first_line_origin: Option<u64>,
    active_cut: Time,
    spanned_reset: bool,
}

impl Default for SnesAvStage {
    fn default() -> Self {
        Self::new()
    }
}

impl SnesAvStage {
    /// Allocate standard SNES VID2 video arenas and PCM staging buffers.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(
            SNES_VIDEO_LINES_CAP,
            SNES_VIDEO_SPANS_CAP,
            SNES_VIDEO_CODES_CAP,
        )
    }

    /// Allocate custom-sized video arenas (for testing short-arena incompleteness).
    #[must_use]
    pub fn with_capacity(lines: usize, spans: usize, codes: usize) -> Self {
        let mut lines_buf = vec![SourceLine::default(); lines].into_boxed_slice();
        let mut spans_buf = vec![SourceSpan::default(); spans].into_boxed_slice();
        let mut codes_buf = vec![PixelCode(0); codes].into_boxed_slice();
        let video_prefix =
            FieldWriter::new(&mut lines_buf, &mut spans_buf, &mut codes_buf).prefix();
        Self {
            lines: lines_buf,
            spans: spans_buf,
            codes: codes_buf,
            pcm: Vec::new(),
            pcm_stereo: Vec::new(),
            field: None,
            video_prefix,
            first_line_origin: None,
            active_cut: Time::snes_master(0),
            spanned_reset: false,
        }
    }

    /// Open a fresh field interval starting at `sys.cut()`.
    ///
    /// If `sys.cut()` is mid-field (`!field.opened_on_edge`), the interval is
    /// marked incomplete (`field.complete == false`), matching ADR-0028 §5.
    #[must_use]
    pub fn begin_field(&mut self, sys: &System<Snes>) -> SnesField {
        let field = predict_field(sys);
        self.pcm.clear();
        self.pcm_stereo.clear();
        self.video_prefix =
            FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes).prefix();
        self.first_line_origin = None;
        self.active_cut = sys.cut();
        self.spanned_reset = false;
        self.field = Some(field);
        field
    }

    /// Discard any staged A/V prefix and open the first post-restore interval
    /// after an external `File` load. A mid-field restore produces an interval
    /// explicitly marked incomplete (`complete == false`, digests omitted).
    #[must_use]
    pub fn on_external_file_restore(&mut self, sys: &System<Snes>) -> SnesField {
        self.discard_prefix();
        self.begin_field(sys)
    }

    /// Drop any staged A/V prefix without opening a new field.
    pub fn discard_prefix(&mut self) {
        self.field = None;
        self.pcm.clear();
        self.pcm_stereo.clear();
        self.first_line_origin = None;
        self.spanned_reset = false;
        self.video_prefix =
            FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes).prefix();
    }

    /// Snapshot the current staged A/V prefix at `self.active_cut` so an
    /// internal debugger stop, rewind, or replay can resume cleanly without
    /// duplicating spans or PCM frames.
    #[must_use]
    pub fn snapshot_prefix(&self) -> Option<SnesAvPrefix> {
        Some(SnesAvPrefix {
            field: self.field?,
            video: self.video_prefix,
            first_line_origin: self.first_line_origin,
            audio_len: self.pcm.len(),
            cut: self.active_cut,
            spanned_reset: self.spanned_reset,
        })
    }

    /// Rewind the staged video and audio arenas back to a previously captured
    /// internal [`SnesAvPrefix`] anchor.
    pub fn restore_prefix(&mut self, prefix: SnesAvPrefix) {
        self.field = Some(prefix.field);
        self.video_prefix = prefix.video;
        self.first_line_origin = prefix.first_line_origin;
        self.pcm.truncate(prefix.audio_len);
        self.pcm_stereo.truncate(prefix.audio_len);
        self.active_cut = prefix.cut;
        self.spanned_reset = prefix.spanned_reset;
    }

    /// Active field descriptor, if an interval is currently open.
    #[must_use]
    pub const fn active_field(&self) -> Option<SnesField> {
        self.field
    }

    /// Advance `sys` toward `target`, appending native VID2 spans and canonical
    /// 48 kHz PCM frames into the staged arenas.
    #[must_use]
    pub fn run_to(
        &mut self,
        sys: &mut System<Snes>,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
    ) -> StopOutcome {
        self.run_to_with_hooks(sys, target, request, observer, ())
    }

    /// Advance `sys` toward `target` with host-supplied profiling hooks.
    #[must_use]
    pub fn run_to_with_hooks<H: crate::profile::Hooks>(
        &mut self,
        sys: &mut System<Snes>,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        hooks: H,
    ) -> StopOutcome {
        self.run_to_with_fault_probe(sys, target, request, observer, None, hooks)
    }

    #[allow(clippy::large_types_passed_by_value)]
    fn run_to_with_fault_probe<H: crate::profile::Hooks>(
        &mut self,
        sys: &mut System<Snes>,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        probe: Option<&mut FaultProbe>,
        hooks: H,
    ) -> StopOutcome {
        let field = match self.field {
            Some(field) => field,
            None => self.begin_field(sys),
        };
        let pending_reset = sys.machine().state.reset;
        let field_start_master = sys
            .machine()
            .board
            .clocks()
            .frontiers(field.start)
            .map_or(field.start.edge, |(m, _)| m);
        let cut_line_origin = field
            .start_cut
            .map(|cut| (cut.raster, field_start_master.saturating_sub(cut.offset)));

        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        writer.resume(self.video_prefix);
        let mut first_line_origin = self.first_line_origin;
        let outcome = if observer.is_noop_play()
            && hooks.is_noop()
            && request.is_empty()
            && target != SnesTimebase::TERMINAL
            && sys.machine().can_run_play_fast()
        {
            let mut sink =
                DirectVideoSink::new(&mut writer, &mut first_line_origin, cut_line_origin);
            run_play_fast(sys, target, &mut sink, &mut self.pcm, &mut self.pcm_stereo)
        } else {
            let mut stage_obs = StageObserver {
                inner: observer,
                writer: &mut writer,
                pcm: &mut self.pcm,
                pcm_stereo: &mut self.pcm_stereo,
                first_line_origin: &mut first_line_origin,
                cut_line_origin,
            };
            run_inner(sys, target, request, &mut stage_obs, probe, false, hooks)
        };
        self.video_prefix = writer.prefix();
        self.first_line_origin = first_line_origin;
        self.active_cut = sys.cut();
        if pending_reset.is_some_and(|at| at < sys.machine().state.master) {
            self.spanned_reset = true;
        }
        outcome
    }

    /// Advance `sys` to the active field's predicted target.
    #[must_use]
    pub fn run_field(
        &mut self,
        sys: &mut System<Snes>,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
    ) -> StopOutcome {
        self.run_field_with_hooks(sys, request, observer, ())
    }

    /// Advance `sys` to the active field's predicted target with profiling hooks.
    #[must_use]
    pub fn run_field_with_hooks<H: crate::profile::Hooks>(
        &mut self,
        sys: &mut System<Snes>,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        hooks: H,
    ) -> StopOutcome {
        self.run_field_with_fault_probe(sys, request, observer, None, hooks)
    }

    /// Like [`Self::run_field_with_hooks`], with optional physical guest-fault
    /// instrumentation.
    #[must_use]
    pub fn run_field_with_fault_probe<H: crate::profile::Hooks>(
        &mut self,
        sys: &mut System<Snes>,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        probe: Option<&mut FaultProbe>,
        hooks: H,
    ) -> StopOutcome {
        let target = match self.field {
            Some(field) => field.target,
            None => self.begin_field(sys).target,
        };
        self.run_to_with_fault_probe(sys, target, request, observer, probe, hooks)
    }

    /// Finalize the staged A/V arenas into a [`SnesPublishedField`].
    ///
    /// Returns `None` if no field interval is open. If the interval was opened
    /// mid-field without a matching prefix (e.g. external `File` restore) or
    /// the video arenas overflowed, `video.info.complete` and `audio_complete`
    /// are `false`, and both `video_digest` and `audio_digest` are `None`.
    #[must_use]
    pub fn finish(&mut self, sys: &System<Snes>) -> Option<SnesPublishedField<'_>> {
        let field = self.field.take()?;
        let raster = sys.machine().state.raster;
        let end_cut = sys.cut();
        let grid = sys.machine().board.clocks();
        let start_master = grid
            .convert(field.start, DomainId::SnesMaster)
            .map_or(field.start.edge, |(q, _)| q);
        let end_master = grid
            .convert(end_cut, DomainId::SnesMaster)
            .map_or(end_cut.edge, |(q, _)| q);

        let end_at_boundary = at_field_boundary(sys);
        let aligned = field.predicted
            && field.opened_on_edge
            && end_at_boundary
            && !self.spanned_reset
            && end_cut == field.target
            && raster.frame == field.index;
        let parity = if !raster.interlace {
            Parity::Progressive
        } else if raster.field {
            Parity::Odd
        } else {
            Parity::Even
        };
        let overscan = raster.overscan();
        let interlaced = raster.interlace;

        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        writer.resume(self.video_prefix);
        let info = FieldInfo {
            index: field.index,
            complete: field.complete && self.video_prefix.complete(),
            aperture: Aperture::FullRaster,
            standard: field.standard,
            start: start_master,
            end: end_master,
            parity,
            aligned,
            start_cut: field.start_cut,
        };
        let origin = self.first_line_origin.unwrap_or(start_master);
        let video = writer.finish_source(info, SNES_VIDEO_SOURCE, origin);
        let complete = video.info.complete;
        let video_digest = video.digest();
        let audio_digest = if complete {
            let first = self.pcm.first().map_or(0, |sample| sample.index);
            audio_digest(first, &self.pcm_stereo)
        } else {
            None
        };

        Some(SnesPublishedField {
            video,
            audio: &self.pcm,
            audio_complete: complete,
            video_digest,
            audio_digest,
            overscan,
            interlaced,
            pixel_aspect: SNES_PIXEL_ASPECT_RATIO,
            buffer_pixel_aspect: SNES_HIRES_PIXEL_ASPECT_RATIO,
        })
    }
}

pub(super) struct DirectVideoSink<'a, 'w> {
    writer: &'a mut FieldWriter<'w>,
    first_line_origin: &'a mut Option<u64>,
    cut_line_origin: Option<(u16, u64)>,
    buf: [PixelCode; SNES_PRESENT_WIDTH],
    len: usize,
    raster: u16,
    start: u64,
    next_master: u64,
    period: u32,
}

impl<'a, 'w> DirectVideoSink<'a, 'w> {
    pub(super) fn new(
        writer: &'a mut FieldWriter<'w>,
        first_line_origin: &'a mut Option<u64>,
        cut_line_origin: Option<(u16, u64)>,
    ) -> Self {
        Self {
            writer,
            first_line_origin,
            cut_line_origin,
            buf: [PixelCode(0); SNES_PRESENT_WIDTH],
            len: 0,
            raster: 0,
            start: 0,
            next_master: 0,
            period: 0,
        }
    }

    pub(super) fn flush(&mut self) {
        if self.len == 0 {
            return;
        }
        if self.first_line_origin.is_none() {
            let origin = match self.cut_line_origin {
                Some((cut_raster, cut_origin)) if cut_raster == self.raster => cut_origin,
                _ => self.start.saturating_sub(92),
            };
            *self.first_line_origin = Some(origin);
        }
        self.writer.span(
            Span {
                raster: self.raster,
                start: self.start,
                period: u64::from(self.period),
            },
            &self.buf[..self.len],
        );
        self.len = 0;
    }
}

impl top_sppu::PixelSink for DirectVideoSink<'_, '_> {
    fn pixel(&mut self, raster: u16, master: u64, code: u32) {
        self.pixel_with_period(raster, master, 4, code);
    }

    fn pixel_with_period(&mut self, raster: u16, master: u64, period: u32, code: u32) {
        if self.len > 0
            && self.raster == raster
            && self.period == period
            && self.next_master == master
            && self.len < self.buf.len()
        {
            self.buf[self.len] = PixelCode(code);
            self.len += 1;
            self.next_master += u64::from(period);
            return;
        }
        self.flush();
        self.raster = raster;
        self.start = master;
        self.period = period;
        self.next_master = master + u64::from(period);
        self.buf[0] = PixelCode(code);
        self.len = 1;
    }

    fn pixel_run(&mut self, raster: u16, master: u64, period: u32, codes: &[u32]) {
        if codes.is_empty() {
            return;
        }
        self.flush();
        if self.first_line_origin.is_none() {
            let origin = match self.cut_line_origin {
                Some((cut_raster, cut_origin)) if cut_raster == raster => cut_origin,
                _ => master.saturating_sub(92),
            };
            *self.first_line_origin = Some(origin);
        }
        let step = u64::from(period);
        let mut offset = 0usize;
        while offset < codes.len() {
            let n = (codes.len() - offset).min(self.buf.len());
            for (dst, &src) in self.buf[..n].iter_mut().zip(&codes[offset..offset + n]) {
                *dst = PixelCode(src);
            }
            self.writer.span(
                Span {
                    raster,
                    start: master + u64::try_from(offset).unwrap_or(0) * step,
                    period: step,
                },
                &self.buf[..n],
            );
            offset += n;
        }
    }
}

struct StageObserver<'a, 'w> {
    inner: &'a mut dyn DebugObserver,
    writer: &'a mut FieldWriter<'w>,
    pcm: &'a mut Vec<SnesSample>,
    pcm_stereo: &'a mut Vec<[i16; 2]>,
    first_line_origin: &'a mut Option<u64>,
    cut_line_origin: Option<(u16, u64)>,
}

impl DebugObserver for StageObserver<'_, '_> {
    fn is_quiet(&self) -> bool {
        self.inner.is_quiet()
    }

    fn wants_raster_events(&self) -> bool {
        self.inner.wants_raster_events()
    }

    fn raster_event(&mut self, event: super::RasterEvent) {
        self.inner.raster_event(event);
    }

    fn edge(&mut self, at: Time) {
        self.inner.edge(at);
    }

    fn bus(&mut self, beat: BusBeat) {
        self.inner.bus(beat);
    }

    fn fault(&mut self, event: super::FaultEvent) {
        self.inner.fault(event);
    }

    fn sa1_execute(&self, pc: u32) -> bool {
        self.inner.sa1_execute(pc)
    }

    fn sa1_cycle(&mut self, at: Time, cycle: super::Sa1Cycle) {
        self.inner.sa1_cycle(at, cycle);
    }

    fn gsu_execute(&self, pc: u32) -> bool {
        self.inner.gsu_execute(pc)
    }

    fn nec_execute(&self, pc: u16) -> bool {
        self.inner.nec_execute(pc)
    }

    fn nec_retired(&mut self, at: Time, pc: u16, regs: top_upd77c25::Registers) -> bool {
        self.inner.nec_retired(at, pc, regs)
    }

    fn st018_execute(&self, pc: u32) -> bool {
        self.inner.st018_execute(pc)
    }

    fn st018_retired(&mut self, at: Time, pc: u32, regs: &super::St018Registers) -> bool {
        self.inner.st018_retired(at, pc, regs)
    }

    fn cx4_execute(&self, pc: u32) -> bool {
        self.inner.cx4_execute(pc)
    }

    fn cx4_retired(&mut self, at: Time, pc: u32, regs: top_hg51b::Registers) -> bool {
        self.inner.cx4_retired(at, pc, regs)
    }

    fn apu_cycle(&mut self, at: Time, cycle: SpcCycle) {
        self.inner.apu_cycle(at, cycle);
    }

    fn apu_sample(&mut self, at: Time, stems: SampleStems) {
        self.inner.apu_sample(at, stems);
    }

    fn audio_voice_mask(&self) -> u8 {
        self.inner.audio_voice_mask()
    }

    fn monitor_pcm(&mut self, sample: SnesSample) {
        self.inner.monitor_pcm(sample);
    }

    fn wants_spc_capture(&self) -> bool {
        self.inner.wants_spc_capture()
    }

    fn spc_capture(&mut self, snapshot: super::SpcSnapshot<'_>) {
        self.inner.spc_capture(snapshot);
    }

    fn pcm(&mut self, sample: SnesSample) {
        self.inner.pcm(sample);
        self.pcm.push(sample);
        self.pcm_stereo.push(sample.stereo);
    }

    fn video(&mut self, span: Span, codes: &[PixelCode]) {
        if self.first_line_origin.is_none() && !codes.is_empty() {
            let origin = match self.cut_line_origin {
                Some((cut_raster, cut_origin)) if cut_raster == span.raster => cut_origin,
                _ => span.start.saturating_sub(92),
            };
            *self.first_line_origin = Some(origin);
        }
        self.inner.video(span, codes);
        self.writer.span(span, codes);
    }

    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        self.inner.cpu_access(beat)
    }

    fn wants_echo_writes(&self) -> bool {
        self.inner.wants_echo_writes()
    }

    fn echo_write(&mut self, at: Time, address: u16, value: u8) {
        self.inner.echo_write(at, address, value);
    }

    fn wants_trace(&self) -> bool {
        self.inner.wants_trace()
    }

    fn cpu_execute(&self, pc: u32) -> bool {
        self.inner.cpu_execute(pc)
    }

    fn apu_execute(&self, pc: u16) -> bool {
        self.inner.apu_execute(pc)
    }

    fn cpu_fetch(
        &mut self,
        at: Time,
        pc: u32,
        opcode: u8,
        pins: top_w65c816::CycleProposal,
        pre_regs: top_w65c816::Registers,
    ) {
        self.inner.cpu_fetch(at, pc, opcode, pins, pre_regs);
    }

    fn cpu_interrupt_start(&mut self, pre_pc: u32, pre_s: u16) {
        self.inner.cpu_interrupt_start(pre_pc, pre_s);
    }

    fn cpu_retired(
        &mut self,
        at: Time,
        next_pc: u32,
        regs: top_w65c816::Registers,
        dormant: top_w65c816::Dormant,
    ) -> bool {
        self.inner.cpu_retired(at, next_pc, regs, dormant)
    }

    fn cpu_interrupt(
        &mut self,
        at: Time,
        vector: u16,
        handler_pc: u32,
        regs: top_w65c816::Registers,
    ) -> bool {
        self.inner.cpu_interrupt(at, vector, handler_pc, regs)
    }

    fn cpu_wake(&mut self, at: Time, next_pc: u32, regs: top_w65c816::Registers) -> bool {
        self.inner.cpu_wake(at, next_pc, regs)
    }

    fn apu_access(
        &mut self,
        at: Time,
        cycle: SpcCycle,
        role: top_spc700::CycleRole,
        ipl_enabled: bool,
        aram_writable: bool,
        pre_regs: top_spc700::Registers,
    ) -> bool {
        self.inner
            .apu_access(at, cycle, role, ipl_enabled, aram_writable, pre_regs)
    }

    fn apu_retired(
        &mut self,
        at: Time,
        regs: top_spc700::Registers,
        halted: Option<top_spc700::Halt>,
    ) -> bool {
        self.inner.apu_retired(at, regs, halted)
    }

    fn apu_reset(&mut self, at: Time) {
        self.inner.apu_reset(at);
    }
}

/// Whether the current cut lies on an exact physical raster wrap boundary
/// (`V=0, H=0` on `DomainId::SnesMaster`).
pub(super) fn at_field_boundary(system: &System<Snes>) -> bool {
    let cut = system.cut();
    if cut.domain != DomainId::SnesMaster {
        return false;
    }
    let state = &system.machine().state;
    if state.master == 0 {
        return state.raster.v == 0 && state.raster.h == 0;
    }
    let mut next = state.raster.inner();
    next.advance(system.machine().board.pal());
    next.v == 0 && next.h == 0
}

/// Predict the next physical SNES field wrap from the current cut, assuming
/// no subsequent guest register writes (ADR-0028 §5).
pub(super) fn predict_field(system: &System<Snes>) -> SnesField {
    let start = system.cut();
    let board = system.machine().board;
    let pal = board.pal();
    let grid = board.clocks();
    let state = &system.machine().state;
    let opened_on_edge = at_field_boundary(system);
    let cap = if pal { PAL_FIELD_CAP } else { NTSC_FIELD_CAP };
    let master_floor = grid
        .convert(start, DomainId::SnesMaster)
        .map_or(state.master, |(q, _)| q);

    let mut r = state.raster.inner();
    if state.master > 0 {
        r.advance(pal);
    }
    let open_frame = r.frame;
    let open_field = r.field;
    let open_interlace = if r.v == 0 {
        r.setini & 1 != 0
    } else {
        r.interlace
    };
    let open_overscan = if r.v == 0 {
        r.setini & 4 != 0
    } else {
        r.display_end == 240
    };
    let start_cut = if opened_on_edge {
        None
    } else {
        Some(FieldCut {
            raster: r.v,
            offset: u64::from(r.h),
            line_ticks: u64::from(r.line_clocks(pal)),
        })
    };

    let mut delta: u64 = 0;
    let mut predicted = false;
    for _ in 0..320 {
        if !pal && r.field && r.v == 240 && r.h <= 1292 {
            r.short_line = r.setini & 1 == 0;
        }
        let rem = u64::from(r.line_clocks(pal) - r.h);
        delta = delta.saturating_add(rem);
        if delta > cap {
            break;
        }
        r.h = 0;
        r.short_line = false;
        if r.v == 0 {
            r.interlace = r.setini & 1 != 0;
            r.display_end = if r.setini & 4 != 0 { 240 } else { 225 };
        }
        r.v += 1;
        if r.v == r.lines(pal) {
            predicted = true;
            break;
        }
    }

    let candidate = if predicted {
        state.master.checked_add(delta)
    } else {
        master_floor.checked_add(cap)
    };
    let target = candidate
        .map(Time::snes_master)
        .filter(|&t| grid.is_live(t))
        .unwrap_or(SnesTimebase::TERMINAL);

    let parity = if !open_interlace {
        Parity::Progressive
    } else if open_field {
        Parity::Odd
    } else {
        Parity::Even
    };

    SnesField {
        start,
        target,
        index: open_frame,
        parity,
        standard: if pal {
            VideoStandard::Pal
        } else {
            VideoStandard::Ntsc
        },
        overscan: open_overscan,
        opened_on_edge,
        predicted,
        complete: opened_on_edge,
        start_cut,
    }
}
