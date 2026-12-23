// SPDX-License-Identifier: MPL-2.0
//! Canonical GBA LCD spans and the bounded field publication cut (ADR-0034).

use alloc::{boxed::Box, vec};

use top_agb_ppu::ports::AgbPixelSink;
use top_bus::av::{
    Aperture, Field, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceLine, SourceSpan,
    Span, VideoStandard,
};

use super::{
    GBA_VIDEO_SOURCE, Gba, GbaCut, GbaExt, GbaFieldExt, MasterCycle, OWNER, RunError, System,
    board::{FIELD, Machine, reference},
    check_target,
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

/// Gathers the pixel pairs of one PPU advance and sends them when it is
/// dropped, before any other output of the board.
pub(super) struct PixelOutput<'a> {
    out: &'a mut dyn FrameSink,
    wanted: bool,
    even: PixelCode,
    power: Power,
    /// Column and span of the first pair in `codes`.
    x: u16,
    first: Span,
    codes: [PixelCode; GBA_LCD_WIDTH],
    len: usize,
}

impl<'a> PixelOutput<'a> {
    pub(super) fn new(out: &'a mut dyn FrameSink, power: Power) -> Self {
        Self {
            wanted: out.wants_pixels(),
            out,
            even: PixelCode(0),
            power,
            x: 0,
            first: Span {
                raster: 0,
                start: 0,
                period: 0,
            },
            codes: [PixelCode(0); GBA_LCD_WIDTH],
            len: 0,
        }
    }

    fn pair(&mut self, x: u16, y: u16, start: u64, pair: [PixelCode; 2]) {
        // Pairs are eight oscillator cycles apart unless the line changes.
        let follows = self.len != 0
            && self.len < GBA_LCD_WIDTH
            && self.first.raster == y
            && usize::from(x) == usize::from(self.x) + self.len
            && start == self.first.start + PAIR_TICKS * (self.len / 2) as u64;
        if !follows {
            self.flush();
            self.x = x;
            self.first = Span {
                raster: y,
                start,
                period: 0,
            };
        }
        self.codes[self.len..self.len + 2].copy_from_slice(&pair);
        self.len += 2;
    }

    fn flush(&mut self) {
        if self.len != 0 {
            let codes = &self.codes[..self.len];
            self.out
                .positioned_groups(self.x, self.first, PAIR_TICKS, 2, codes);
            self.len = 0;
        }
    }
}

impl Drop for PixelOutput<'_> {
    fn drop(&mut self) {
        self.flush();
    }
}

impl AgbPixelSink for PixelOutput<'_> {
    fn pixel(&mut self, at: MasterCycle, x: u16, y: u16, bgr555: u16) {
        if self.wanted {
            let code = PixelCode(GBA_VIDEO_SOURCE.pixel_tag() | u32::from(bgr555));
            if x & 1 == 0 {
                self.even = code;
            } else {
                // Both pixels become visible at this edge. The next pair
                // starts a distinct span eight oscillator cycles later.
                self.pair(x - 1, y, self.power.edge(at.0), [self.even, code]);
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

impl Machine {
    /// Exclusive end of a retained field: its physical edge or ceiling.
    pub(super) fn field_target(&self, field: GbaField) -> GbaCut {
        GbaCut::new(
            self.field_edge(field)
                .unwrap_or(field.ceiling)
                .min(field.ceiling),
        )
    }

    fn field_edge(&self, field: GbaField) -> Option<u64> {
        let live = self
            .firmware
            .power
            .next(self.devices.ppu.next_field_edge().0);
        let live = if live == field.start.edge() && field.first_pixel.is_some() {
            live.saturating_add(FIELD_TICKS)
        } else {
            live
        };
        (live != u64::MAX && !self.resets_at(live)).then_some(live)
    }
}

impl GbaFieldExt for System<Gba> {
    fn gba_field(&self) -> GbaField {
        let start = self.gba_cut();
        let sys = self.machine();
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

    fn gba_field_target(&self, field: GbaField) -> GbaCut {
        self.machine().field_target(field)
    }

    fn run_gba_field(
        &mut self,
        field: GbaField,
        out: &mut dyn FrameSink,
    ) -> Result<GbaCut, RunError> {
        self.run_gba_field_prefix(field, GbaCut::new(u64::MAX), out)
    }

    fn run_gba_field_prefix(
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
        check_target(self, target)?;
        if current == target {
            return Ok(current);
        }
        let mut access = self.access(&OWNER);
        let mut pass = access.begin_pass();
        let machine = pass.machine_mut();
        machine.mutation_admitted = false;
        let end = loop {
            let target = machine.field_target(field).min(limit);
            machine.run_quiet(target.edge(), out);
            let edge = machine.next();
            if edge >= target.edge() {
                break target;
            }
            machine.step(edge, out, None);
        };
        pass.commit(end.into());
        Ok(end)
    }

    fn finish_gba_field<'a>(&self, field: GbaField, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        let end = self.gba_cut();
        if end != self.gba_field_target(field) {
            return None;
        }
        let aligned = self.machine().field_edge(field) == Some(end.edge());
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
            .machine()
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
