// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, vec};

use top_bus::av::{
    FieldPrefix, FieldWriter, FrameSink, PixelCode, SourceId, SourceLine, SourceSpan, Span,
};
use top_mikey::{LcdPixel, PIXEL_TICKS};

/// Canonical Atari Lynx LCD width in pixels.
pub const LYNX_WIDTH: usize = 160;
/// Canonical Atari Lynx LCD height in visible lines.
pub const LYNX_HEIGHT: usize = 102;
/// Master ticks (16 MHz) per canonical LCD pixel transfer.
pub const LYNX_PIXEL_PERIOD: u64 = PIXEL_TICKS as u64;
/// Preallocated `SourceLine` capacity per logical frame (ADR-0027 §1.4).
pub const LYNX_VIDEO_LINES_CAP: usize = 256;
/// Preallocated `SourceSpan` capacity per logical frame (ADR-0027 §1.4).
pub const LYNX_VIDEO_SPANS_CAP: usize = 512;
/// Preallocated `PixelCode` capacity per logical frame (ADR-0027 §1.4).
pub const LYNX_VIDEO_CODES_CAP: usize = 32_768;

/// Canonical blank pixel code on `SourceId::LynxLcd` for Lynx I forced-low `REST`.
pub const LYNX_PIXEL_BLANK: PixelCode =
    PixelCode(SourceId::LynxLcd.pixel_tag() | PixelCode::SOURCE_BLANK);

/// Encode a resolved 12-bit `$GBR` colour (`bits 11..8 = G`, `7..4 = B`,
/// `3..0 = R`) on `SourceId::LynxLcd`.
#[must_use]
#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
pub const fn lynx_gbr_pixel(gbr: u16) -> PixelCode {
    PixelCode(SourceId::LynxLcd.pixel_tag() | ((gbr & 0x0fff) as u32))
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
