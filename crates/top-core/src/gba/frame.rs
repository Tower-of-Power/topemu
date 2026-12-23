// SPDX-License-Identifier: MPL-2.0
//! Canonical GBA LCD spans and the bounded field publication cut (ADR-0034).

use alloc::{boxed::Box, vec};

use top_agb_ppu::ports::AgbPixelSink;
use top_bus::av::{
    Aperture, Field, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceLine, SourceSpan,
    Span, VideoStandard,
};

use super::{
    GBA_VIDEO_SOURCE, Gba, GbaCut, MasterCycle, RunError, System,
    board::{FIELD, reference},
    power::Power,
};

/// Width of the canonical GBA LCD aperture.
pub const GBA_LCD_WIDTH: usize = 240;
/// Height of the canonical GBA LCD aperture.
pub const GBA_LCD_HEIGHT: usize = 160;

const FIELD_TICKS: u64 = reference(FIELD);
const LINE_TICKS: u64 = reference(1232);
const VBLANK_TICKS: u64 = 68 * LINE_TICKS;
const PAIR_TICKS: u64 = reference(8);
const FIRST_PAIR: u64 = reference(53);
const STARTUP_LINE_ZERO: u64 = reference(2690);
const LCD_PAIRS: usize = GBA_LCD_WIDTH * GBA_LCD_HEIGHT / 2;

pub(super) struct PixelOutput<'a> {
    out: &'a mut dyn FrameSink,
    even: PixelCode,
    power: Power,
}

impl<'a> PixelOutput<'a> {
    pub(super) fn new(out: &'a mut dyn FrameSink, power: Power) -> Self {
        Self {
            out,
            even: PixelCode(0),
            power,
        }
    }
}

impl AgbPixelSink for PixelOutput<'_> {
    fn pixel(&mut self, at: MasterCycle, x: u16, y: u16, bgr555: u16) {
        if self.out.wants_pixels() {
            let code = PixelCode(GBA_VIDEO_SOURCE.pixel_tag() | u32::from(bgr555));
            if x & 1 == 0 {
                self.even = code;
            } else {
                // Both pixels become visible at this edge. The next pair
                // starts a distinct span eight oscillator cycles later.
                let span = Span {
                    raster: y,
                    start: self.power.edge(at.0),
                    period: 0,
                };
                self.out.positioned_span(x - 1, span, &[self.even, code]);
            }
        }
    }
}

/// Session-lent LCD buffers large enough for a full captured field.
#[derive(Clone)]
pub struct GbaVideoArena {
    lines: Box<[SourceLine]>,
    spans: Box<[SourceSpan]>,
    codes: Box<[PixelCode]>,
}

impl Default for GbaVideoArena {
    fn default() -> Self {
        Self {
            lines: vec![SourceLine::default(); GBA_LCD_HEIGHT].into_boxed_slice(),
            spans: vec![SourceSpan::default(); LCD_PAIRS].into_boxed_slice(),
            codes: vec![PixelCode(0); GBA_LCD_WIDTH * GBA_LCD_HEIGHT].into_boxed_slice(),
        }
    }
}

impl GbaVideoArena {
    /// Start a field capture. Retain the writer or its prefix across stops.
    #[must_use]
    pub fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

/// Host interval opened at a canonical cut. Keep it across debugger stops
/// so the ceiling and the expected picture prefix stay anchored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaField {
    pub start: GbaCut,
    ceiling: u64,
    index: u64,
    first_pixel: Option<u64>,
    clock_offset: u64,
}

impl System<Gba> {
    /// Open a field at the current cut. Starting in the middle of an
    /// interval captures the suffix and produces an incomplete field.
    #[must_use]
    pub fn gba_field(&self) -> GbaField {
        let start = self.gba_cut();
        let sys = &self.machine.sys;
        let edge = start.edge();
        let boundary = sys.firmware.power.next(sys.devices.ppu.next_field_edge().0) == edge
            && !sys.resets_at(edge);
        let first_pixel = if edge == 0 {
            Some(STARTUP_LINE_ZERO + FIRST_PAIR)
        } else if boundary {
            edge.checked_add(VBLANK_TICKS + FIRST_PAIR)
        } else {
            None
        };
        GbaField {
            start,
            ceiling: edge.saturating_add(FIELD_TICKS),
            index: sys.board.fields + u64::from(boundary),
            first_pixel,
            clock_offset: sys.firmware.power.offset,
        }
    }

    /// Re-evaluate the pending physical boundary within the retained ceiling.
    #[must_use]
    pub fn gba_field_target(&self, field: GbaField) -> GbaCut {
        GbaCut::new(
            self.field_edge(field)
                .unwrap_or(field.ceiling)
                .min(field.ceiling),
        )
    }

    fn field_edge(&self, field: GbaField) -> Option<u64> {
        let sys = &self.machine.sys;
        let live = sys.firmware.power.next(sys.devices.ppu.next_field_edge().0);
        let live = if live == field.start.edge() && field.first_pixel.is_some() {
            live.saturating_add(FIELD_TICKS)
        } else {
            live
        };
        (live != u64::MAX && !sys.resets_at(live)).then_some(live)
    }

    /// Run to the retained field's exclusive physical edge or ceiling.
    /// The caller can pair the LCD writer with a PCM sink via `FrameSink`.
    ///
    /// # Errors
    /// Rejects a field outside the current continuation or invalid state.
    pub fn run_gba_field(
        &mut self,
        field: GbaField,
        out: &mut dyn FrameSink,
    ) -> Result<GbaCut, RunError> {
        self.run_gba_field_prefix(field, GbaCut::new(u64::MAX), out)
    }

    /// Retain the field ceiling while accepting an earlier caller cut.
    ///
    /// # Errors
    /// Rejects cuts before the current continuation.
    pub fn run_gba_field_prefix(
        &mut self,
        field: GbaField,
        limit: GbaCut,
        out: &mut dyn FrameSink,
    ) -> Result<GbaCut, RunError> {
        let current = self.gba_cut();
        if current < field.start {
            return Err(RunError::PastCut);
        }
        let target = self.gba_field_target(field).min(limit);
        self.check_target(target)?;
        if current == target {
            return Ok(current);
        }
        self.machine.sys.mutation_admitted = false;
        loop {
            let target = self.gba_field_target(field).min(limit);
            self.machine.sys.run_quiet(target.edge(), out);
            let edge = self.machine.sys.next();
            if edge >= target.edge() {
                self.machine.set_cut(target.into());
                return Ok(target);
            }
            self.machine.sys.step(edge, out, None);
        }
    }

    /// Publish the captured prefix. A ceiling or a missing or truncated
    /// picture prefix yields a field with no canonical digest.
    #[must_use]
    pub fn finish_gba_field<'a>(
        &self,
        field: GbaField,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        let end = self.gba_cut();
        if end != self.gba_field_target(field) {
            return None;
        }
        let aligned = self.field_edge(field) == Some(end.edge());
        let complete = writer.prefix().codes() == GBA_LCD_WIDTH * GBA_LCD_HEIGHT;
        let mut output = writer.finish(FieldInfo {
            index: field.index,
            complete: aligned && complete,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: field.start.edge(),
            end: end.edge(),
            parity: Parity::Progressive,
            aligned,
            start_cut: None,
        });
        output.source = GBA_VIDEO_SOURCE;
        let pause = self
            .machine
            .sys
            .firmware
            .power
            .offset
            .saturating_sub(field.clock_offset);
        output.info.complete &= field
            .first_pixel
            .is_some_and(|first| picture_matches(&output, first, pause));
        Some(output)
    }
}

fn picture_matches(output: &Field<'_>, first_pixel: u64, pause: u64) -> bool {
    let mut previous_gap = 0;
    output.lines.len() == GBA_LCD_HEIGHT
        && output.lines.iter().enumerate().all(|(y, line)| {
            let first = line.first_span as usize;
            let count = line.span_count as usize;
            usize::from(line.raster) == y
                && count == GBA_LCD_WIDTH / 2
                && output.spans.get(first..first + count).is_some_and(|spans| {
                    spans.iter().enumerate().all(|(pair, span)| {
                        let nominal = first_pixel
                            .saturating_add(y as u64 * LINE_TICKS + pair as u64 * PAIR_TICKS);
                        let actual = line.origin.saturating_add(span.start);
                        let Some(gap) = actual.checked_sub(nominal) else {
                            return false;
                        };
                        if gap < previous_gap || gap > pause {
                            return false;
                        }
                        previous_gap = gap;
                        span.period == 0 && span.count == 2
                    })
                })
        })
}
