// SPDX-License-Identifier: MPL-2.0
//! Canonical `VID2` video output (`SourceId::TdoClio`), field cut geometry,
//! and preallocated video arenas for `System<Tdo>` (ADR-0026).

use alloc::{boxed::Box, vec};
use top_bus::av::{
    FieldCut, FieldPrefix, FieldWriter, FrameSink, Parity, PixelCode, SourceLine, SourceSpan, Span,
    VideoStandard,
};
use top_time::Time;

use super::machine::VideoOut;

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
    pub(super) opened_on_edge: bool,
    pub(super) parity: Parity,
    pub(super) standard: VideoStandard,
    pub(super) retime: u32,
    pub(super) index: u64,
    pub(super) video_origin: u64,
    pub(super) start_cut: Option<FieldCut>,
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
