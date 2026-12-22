// SPDX-License-Identifier: MPL-2.0
//! Bounded batches borrowed by the session from a retained execution pass.

use top_audio::a5200::RATE;
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};

use super::{COLOUR_TICKS, Machine, video::LINE_CLOCKS};

pub(super) struct Output<'a> {
    sink: &'a mut dyn FrameSink,
    pub(super) lazy_audio: super::lazy_audio::LazyAudio,
    pixels: bool,
    origin: u64,
    span: Span,
    words: [PixelCode; LINE_CLOCKS],
    clocks: usize,
    first: u64,
    frames: [[i16; 2]; 64],
    samples: usize,
}

impl<'a> Output<'a> {
    pub(super) fn new(sink: &'a mut dyn FrameSink) -> Self {
        Self {
            pixels: sink.wants_pixels(),
            sink,
            lazy_audio: super::lazy_audio::LazyAudio::default(),
            origin: 0,
            span: Span {
                raster: 0,
                start: 0,
                period: COLOUR_TICKS,
            },
            words: [PixelCode(0); LINE_CLOCKS],
            clocks: 0,
            first: 0,
            frames: [[0; 2]; 64],
            samples: 0,
        }
    }

    pub(super) const fn wants_pixels(&self) -> bool {
        self.pixels
    }

    pub(super) fn pixel(&mut self, raster: u16, origin: u64, at: u64, code: PixelCode) {
        if !self.pixels {
            return;
        }
        let count = self.clocks as u64;
        if self.origin != origin
            || self.span.raster != raster
            || self.clocks == LINE_CLOCKS
            || self.span.start + count * COLOUR_TICKS != at
        {
            self.flush_video();
        }
        if self.clocks == 0 {
            self.origin = origin;
            self.span.raster = raster;
            self.span.start = at;
        }
        self.words[self.clocks] = code;
        self.clocks += 1;
    }

    pub(super) fn pixels(&mut self, raster: u16, origin: u64, at: u64, words: &[PixelCode]) {
        if !self.pixels || words.is_empty() {
            return;
        }
        // Use the scalar entry point for the span boundary and first word.
        self.pixel(raster, origin, at, words[0]);
        let end = self.clocks + words.len() - 1;
        self.words[self.clocks..end].copy_from_slice(&words[1..]);
        self.clocks = end;
    }

    pub(super) fn pcm(&mut self, index: u64, pcm: [i16; 2]) {
        if self.samples == 0 {
            self.first = index;
        }
        self.frames[self.samples] = pcm;
        self.samples += 1;
        if self.samples == self.frames.len() {
            self.flush_pcm();
        }
    }

    fn flush_video(&mut self) {
        if self.clocks != 0 {
            self.sink
                .raster_span(self.origin, self.span, &self.words[..self.clocks]);
            self.clocks = 0;
        }
    }

    fn flush_pcm(&mut self) {
        if self.samples != 0 {
            self.sink.pcm(PcmBatch {
                first: self.first,
                rate: RATE,
                frames: &self.frames[..self.samples],
            });
            self.samples = 0;
        }
    }

    pub(super) fn finish(&mut self) {
        self.flush_video();
        self.flush_pcm();
    }
}

impl Machine {
    pub(super) fn audio_edge(&mut self, at: u64, output: &mut Output<'_>) {
        self.audio
            .clock(at, self.pokey.audio().mixed, |index, pcm| {
                output.pcm(index, pcm);
            });
    }

    pub(super) fn finish_output(&mut self, cut: u64, output: &mut Output<'_>) {
        self.settle_audio(output);
        self.video.finish(cut, |raster, origin, at, code| {
            output.pixel(raster, origin, at, code);
        });
        self.audio.finish(cut, |index, pcm| output.pcm(index, pcm));
        output.finish();
    }
}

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
