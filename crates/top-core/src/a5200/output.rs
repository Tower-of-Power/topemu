// SPDX-License-Identifier: MPL-2.0
//! Bounded batches borrowed by the session from a retained execution pass.

use top_audio::a5200::RATE;
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};

use super::{COLOUR_TICKS, Machine, video::LINE_CLOCKS};

pub(super) struct Output<'a> {
    sink: &'a mut dyn FrameSink,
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

    fn pcm(&mut self, index: u64, pcm: [i16; 2]) {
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
        self.audio.clock(
            at,
            self.pokey.audio().mixed,
            self.board.consol.is_some_and(|latch| latch & 8 != 0),
            |index, pcm| output.pcm(index, pcm),
        );
    }

    pub(super) fn finish_output(&mut self, cut: u64, output: &mut Output<'_>) {
        self.video.finish(cut, |raster, origin, at, code| {
            output.pixel(raster, origin, at, code);
        });
        self.audio.finish(cut, |index, pcm| output.pcm(index, pcm));
        output.finish();
    }
}
