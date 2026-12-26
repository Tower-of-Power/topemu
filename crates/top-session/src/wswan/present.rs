// SPDX-License-Identifier: MPL-2.0
//! One native scan per field. Each field replaces every row of the previous
//! one. Keep all sound batches when several fields form one frame step.

use alloc::{boxed::Box, vec};

use top_core::{
    av::{self, FrameSink, PixelCode, Span},
    wswan::{ROW_DOTS, ROWS},
};
use top_host_api::{AudioSink, FrameRef, PcmBatch, PixelFormat};

use super::{HEIGHT, PCM_RATE, WIDTH, ratio};

pub(super) struct Picture(Box<[u8]>);

impl Picture {
    pub(super) fn new() -> Self {
        Self(vec![0; ROW_DOTS * ROWS * 4].into())
    }

    fn row(&mut self, raster: usize, words: impl Iterator<Item = u32>) {
        let start = raster * ROW_DOTS * 4;
        for (pixel, word) in self.0[start..].chunks_exact_mut(4).zip(words) {
            let rgb = (word & 0xf00) << 8 | (word & 0xf0) << 4 | (word & 0xf);
            pixel.copy_from_slice(&(rgb * 17).to_ne_bytes());
        }
    }

    pub(super) fn restore(&mut self, picture: &[u8]) {
        for (y, row) in picture.chunks_exact(2 * ROW_DOTS).enumerate() {
            let words = row
                .chunks_exact(2)
                .map(|pair| u32::from(u16::from_be_bytes([pair[0], pair[1]])));
            self.row(y, words);
        }
    }

    pub(super) fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.0,
            width: WIDTH,
            height: HEIGHT,
            pitch: WIDTH * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ratio(14, 9),
            field: None,
        }
    }
}

pub(super) struct Output<'a, 'audio> {
    pub video: &'a mut Picture,
    pub audio: Option<&'audio mut dyn AudioSink>,
}

impl FrameSink for Output<'_, '_> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.video
            .row(usize::from(span.raster), codes.iter().map(|code| code.0));
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        if let Some(sink) = &mut self.audio {
            sink.push(PcmBatch {
                first: batch.first,
                rate: PCM_RATE,
                frames: batch.frames,
            });
        }
    }
}
