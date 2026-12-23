// SPDX-License-Identifier: MPL-2.0
//! Bounded batches borrowed by the session from a retained execution pass.

use top_audio::a5200::RATE;
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};

/// Reusable staging for a single armed Atari 5200 interval. A clean first
/// pass publishes this suffix. A pre-stop that processed its own edge
/// discards it and replays into the canonical sink.
#[derive(Default)]
pub struct A5200ArmedOutput {
    records: alloc::vec::Vec<Record>,
    pixels: alloc::vec::Vec<PixelCode>,
    audio: alloc::vec::Vec<[i16; 2]>,
    enabled: bool,
}

enum Record {
    Video {
        origin: u64,
        span: Span,
        first: usize,
        len: usize,
    },
    Audio {
        index: u64,
        first: usize,
        len: usize,
    },
}

impl A5200ArmedOutput {
    pub(super) fn begin(&mut self, enabled: bool) {
        self.records.clear();
        self.pixels.clear();
        self.audio.clear();
        self.enabled = enabled;
    }

    pub(super) fn publish(&self, sink: &mut dyn FrameSink) {
        for record in &self.records {
            match *record {
                Record::Video {
                    origin,
                    span,
                    first,
                    len,
                } => {
                    sink.raster_span(origin, span, &self.pixels[first..first + len]);
                }
                Record::Audio { index, first, len } => {
                    sink.pcm(PcmBatch {
                        first: index,
                        rate: RATE,
                        frames: &self.audio[first..first + len],
                    });
                }
            }
        }
    }
}

impl FrameSink for A5200ArmedOutput {
    fn wants_pixels(&self) -> bool {
        self.enabled
    }

    fn span(&mut self, span: Span, pixels: &[PixelCode]) {
        self.raster_span(span.start, span, pixels);
    }

    fn raster_span(&mut self, origin: u64, span: Span, pixels: &[PixelCode]) {
        self.records.push(Record::Video {
            origin,
            span,
            first: self.pixels.len(),
            len: pixels.len(),
        });
        self.pixels.extend_from_slice(pixels);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.records.push(Record::Audio {
            index: batch.first,
            first: self.audio.len(),
            len: batch.frames.len(),
        });
        self.audio.extend_from_slice(batch.frames);
    }
}
