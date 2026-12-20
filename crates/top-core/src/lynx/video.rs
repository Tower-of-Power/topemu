// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, vec};
use core::convert::Infallible;

use top_bus::av::{
    AudioSink, Field, FieldPrefix, FieldWriter, FrameSink, PixelCode, SourceId, SourceLine,
    SourceSpan, Span,
};
use top_mikey::{Lcd, LcdPixel, PIXEL_TICKS};
use top_state::Slot;
use top_time::Time;

use super::{Lynx, LynxField, Machine, board::TABLE};
use crate::{
    Play, RunOutcome, System,
    exec::{Composition, Execution},
};

/// Canonical Atari Lynx LCD width in pixels.
pub const LYNX_WIDTH: usize = 160;
/// Canonical Atari Lynx LCD height in visible lines.
pub const LYNX_HEIGHT: usize = 102;
/// Master ticks (16 MHz) per canonical LCD pixel transfer.
pub const LYNX_PIXEL_PERIOD: u32 = PIXEL_TICKS;
/// Preallocated `SourceLine` capacity per logical frame (ADR-0027 §1.4).
pub const LYNX_VIDEO_LINES_CAP: usize = 256;
/// Preallocated `SourceSpan` capacity per logical frame (ADR-0027 §1.4).
pub const LYNX_VIDEO_SPANS_CAP: usize = 512;
/// Preallocated `PixelCode` capacity per logical frame (ADR-0027 §1.4).
pub const LYNX_VIDEO_CODES_CAP: usize = 32_768;

/// Canonical blank pixel code on `SourceId::LynxLcd` for Lynx I forced-low `REST`.
pub const LYNX_PIXEL_BLANK: PixelCode =
    PixelCode(((SourceId::LynxLcd as u32) << 24) | PixelCode::SOURCE_BLANK);

/// Encode a resolved 12-bit `$GBR` colour (`bits 11..8 = G`, `7..4 = B`,
/// `3..0 = R`) on `SourceId::LynxLcd`.
#[must_use]
#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
pub const fn lynx_gbr_pixel(gbr: u16) -> PixelCode {
    PixelCode(((SourceId::LynxLcd as u32) << 24) | ((gbr & 0x0fff) as u32))
}

pub(super) fn emit_pixel(pixel: LcdPixel, at: u64, sink: &mut impl FrameSink) {
    let code = if pixel.blank {
        LYNX_PIXEL_BLANK
    } else {
        lynx_gbr_pixel(pixel.gbr)
    };
    sink.span(
        Span {
            raster: u16::from(pixel.raster),
            start: at,
            period: LYNX_PIXEL_PERIOD,
        },
        &[code],
    );
}

/// Output sink capable of rewinding tentative spans on an ADR-0013 debugger stop.
pub trait LynxRetain: FrameSink {
    type Mark: Copy;
    fn mark(&self) -> Self::Mark;
    fn resume(&mut self, mark: Self::Mark);
}

impl LynxRetain for FieldWriter<'_> {
    type Mark = FieldPrefix;

    fn mark(&self) -> FieldPrefix {
        self.prefix()
    }

    fn resume(&mut self, mark: FieldPrefix) {
        FieldWriter::resume(self, mark);
    }
}

impl LynxRetain for () {
    type Mark = ();

    fn mark(&self) {}

    fn resume(&mut self, (): ()) {}
}

/// Preallocated canonical video arenas sized to ADR-0027 §1.4 bounds.
#[derive(Clone)]
pub struct LynxVideoArena {
    lines: Box<[SourceLine]>,
    spans: Box<[SourceSpan]>,
    codes: Box<[PixelCode]>,
}

impl LynxVideoArena {
    /// Allocate arenas with the standard ADR-0027 §1.4 capacities
    /// (`256` lines, `512` spans, `32_768` codes).
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(
            LYNX_VIDEO_LINES_CAP,
            LYNX_VIDEO_SPANS_CAP,
            LYNX_VIDEO_CODES_CAP,
        )
    }

    /// Allocate custom-sized arenas (e.g., to test short-arena incompleteness).
    #[must_use]
    pub fn with_capacity(lines: usize, spans: usize, codes: usize) -> Self {
        Self {
            lines: vec![SourceLine::default(); lines].into_boxed_slice(),
            spans: vec![SourceSpan::default(); spans].into_boxed_slice(),
            codes: vec![PixelCode(0); codes].into_boxed_slice(),
        }
    }

    /// Borrow a fresh `FieldWriter` over these arenas.
    #[must_use]
    pub fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

impl Default for LynxVideoArena {
    fn default() -> Self {
        Self::new()
    }
}

impl System<Lynx> {
    /// Side-effect-free inspection of Mikey's LCD DMA, palette, and scanout state.
    #[must_use]
    pub const fn lynx_lcd(&self) -> &Lcd {
        self.machine.sys.bus.mikey.lcd_ref()
    }

    /// Finalize a captured `FieldWriter` at `field.target` into a canonical
    /// `SourceId::LynxLcd` `Field` for `VID2` digests and presentation.
    #[must_use]
    pub fn finish_lynx_field<'a>(
        &self,
        field: LynxField,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        let info = self.lynx_field_info(field)?;
        Some(writer.finish_source(info, SourceId::LynxLcd, field.video_origin()))
    }

    /// Advance in `Play` mode to `target`, emitting canonical timed colour
    /// spans on `SourceId::LynxLcd`.
    pub fn run_lynx_until_video(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Lynx::reference_bounds(&self.machine.sys, from, target).is_none() {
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
        self.machine.sys.run_with_video(&mut run, from.edge, video);
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    /// Advance in `Play` mode to `target`, publishing canonical video spans
    /// and retained PCM samples.
    pub fn run_lynx_with_av(
        &mut self,
        target: Time,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        let first = self.machine.sys.bus.mixer.index();
        self.machine.sys.bus.pcm.arm(first);
        let outcome = self.run_lynx_until_video(target, recovery, video);
        let keep = matches!(outcome, RunOutcome::Reached(_));
        self.machine.sys.bus.pcm.finish(keep, audio);
        outcome
    }

    /// Advance the remaining portion of a selected `LynxField`, publishing
    /// canonical `SourceId::LynxLcd` video spans and retained PCM samples.
    pub fn run_lynx_field_av(
        &mut self,
        field: LynxField,
        recovery: &mut Slot<Machine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        if self.cut().edge < field.start.edge {
            return RunOutcome::InvalidTarget;
        }
        self.run_lynx_with_av(field.target, recovery, video, audio)
    }
}
