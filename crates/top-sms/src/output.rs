// SPDX-License-Identifier: MPL-2.0
//! Host capture of the board's native video samples and PCM. The workspace
//! is lent to a run and never enters state.

use alloc::vec::Vec;

use top_bus::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_vdp::sms::{SOURCE_WIDTH, VideoSample, VideoSignal};
use top_vdp::ti;

use crate::board::SmsBoard;

/// Retained native VDP output workspace. Samples are borrowed by the sink
/// during the run, then the allocation is reused at the next cut.
pub struct SmsOutput {
    pub samples: Vec<VideoSample>,
    pub pcm: Vec<[i16; 2]>,
    first: Option<(u16, u16, u64)>,
}

impl Default for SmsOutput {
    /// Reserve capture for one native field.
    fn default() -> Self {
        Self::for_board(SmsBoard::Sms2ExportNtsc)
    }
}

impl SmsOutput {
    #[must_use]
    pub fn for_board(board: SmsBoard) -> Self {
        Self {
            samples: Vec::with_capacity(
                usize::from(board.lines_per_field())
                    * usize::from(if board.is_discrete_ti() {
                        ti::PICTURE_DOTS
                    } else {
                        SOURCE_WIDTH
                    }),
            ),
            // One ordinary field at 48 kHz occupies fewer than 1,000 frames.
            pcm: Vec::with_capacity(1_000),
            first: None,
        }
    }

    /// Physical raster row, source column and tick of the first sample.
    #[must_use]
    pub const fn first(&self) -> Option<(u16, u16, u64)> {
        self.first
    }

    /// Publish the captured samples in `start..end` as raster spans.
    pub fn finish_video(
        &mut self,
        video: &mut impl FrameSink,
        (start, end, origin): (u64, u64, u64),
        period: u32,
    ) {
        let first = self
            .samples
            .partition_point(|sample| origin + sample.tick < start);
        let last = self
            .samples
            .partition_point(|sample| origin + sample.tick < end);
        let captured = &self.samples[first..last];
        self.first = captured
            .first()
            .map(|sample| (sample.line, sample.x, origin + sample.tick));
        let mut codes = [PixelCode(0); ti::PICTURE_DOTS as usize];
        for line in captured.chunk_by(|a, b| a.line == b.line && a.x + 1 == b.x) {
            for (dst, sample) in codes.iter_mut().zip(line) {
                *dst = pixel_code(sample.signal);
            }
            video.span(
                Span {
                    raster: line[0].line,
                    start: origin + line[0].tick,
                    period: u64::from(period),
                },
                &codes[..line.len()],
            );
        }
        self.samples.clear();
    }
}

/// Publish the retained PCM frames in `first..end` and clear the workspace.
pub fn publish_sms_pcm(pcm: &mut Vec<[i16; 2]>, audio: &mut impl AudioSink, first: u64, end: u64) {
    // Restore clears discarded provisional output before retained replay.
    let elapsed = end.saturating_sub(first);
    let count = usize::try_from(elapsed)
        .unwrap_or(usize::MAX)
        .min(pcm.len());
    if count != 0 {
        audio.push(PcmBatch {
            first,
            rate: top_audio::RATE,
            frames: &pcm[..count],
        });
    }
    pcm.clear();
}

/// Preserve each VDP's native source code on the family video interface.
#[must_use]
pub fn pixel_code(signal: VideoSignal) -> PixelCode {
    use top_vdp::ti::TiOutput;
    let ti = |output, index| {
        let part = match output {
            TiOutput::Composite => PixelCode::TI_COMPOSITE,
            TiOutput::Component => PixelCode::TI_COMPONENT,
        };
        part | u32::from(index)
    };
    // Preserve border and sync observations in the family source flags.
    PixelCode(match signal {
        VideoSignal::Active(colour) => u32::from(colour),
        VideoSignal::Border(colour) => (1 << 19) | u32::from(colour),
        VideoSignal::ActiveRgb444(colour) => u32::from(colour),
        VideoSignal::BorderRgb444(colour) => (1 << 19) | u32::from(colour),
        VideoSignal::ActiveTi(output, index) => ti(output, index),
        VideoSignal::BorderTi(output, index) => (1 << 19) | ti(output, index),
        VideoSignal::Blank => 1 << 18,
        VideoSignal::Sync => (1 << 18) | (1 << 20),
    })
}
