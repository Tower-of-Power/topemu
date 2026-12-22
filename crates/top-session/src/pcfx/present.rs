// SPDX-License-Identifier: MPL-2.0
//! Canonical PC-FX surface (ADR-0037 §6) and the retained A/V capture.
//!
//! Each `HuC6261` sample is held over its clocks on a 1024-wide line, then
//! converted with the integer matrix of the `HuC6261` header. Progressive fields
//! give 1024 × 240; interlaced fields weave into 1024 × 480. The matrix is
//! presentation (U-1744): digests are taken over the YUV source words.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    av::{
        self, Field, FieldPrefix, FieldWriter, Parity, PixelCode, SourceLine, SourceSpan,
        pcfx::PcfxSample,
    },
    pcfx::{PcfxField, PcfxTimebase, huc6261::Yuv},
};
use top_host_api::{FieldInfo, FrameRef, PcmBatch, PixelFormat, Ratio, Time};

use crate::{FrameDigests, HostedRewindPicture};

/// Revision of the YUV to RGB projection.
pub const PCFX_RGB_REVISION: u8 = 1;

pub(super) const WIDTH: u32 = 1024;
pub(super) const HEIGHT: u32 = 240;
pub(super) const WOVEN_HEIGHT: u32 = 480;
/// Pixel aspect 5:16 (5:8 woven) fits both heights to 4:3.
pub(super) const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};
pub(super) const SAMPLE_RATE: Ratio = Ratio {
    numerator: 48_000,
    denominator: NonZeroU64::MIN,
};

const FIRST_RASTER: u16 = 22;
// One emission per visible line, with slack for a line cut by a reset.
const LINES: usize = 264;
const SPANS: usize = 528;
const CODES: usize = LINES * WIDTH as usize;

/// The retained software picture of a PC-FX field.
#[derive(Clone)]
pub struct PcfxPresentation {
    pub(super) image: HostedRewindPicture,
    pub(super) info: Option<FieldInfo>,
}

impl PcfxPresentation {
    pub(super) fn new() -> Self {
        Self {
            image: blank(HEIGHT),
            info: None,
        }
    }

    #[must_use]
    pub fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            field: self.info.as_ref(),
            ..self.image.as_frame()
        }
    }

    pub(super) fn render(&mut self, field: &Field<'_>, info: FieldInfo) {
        let parity = field.info.parity;
        let height = if parity == Parity::Progressive {
            HEIGHT
        } else {
            WOVEN_HEIGHT
        };
        // A woven picture keeps the other field's rows.
        if self.image.height != height {
            self.image = blank(height);
        } else if parity == Parity::Progressive {
            self.image.pixels.fill(0);
        }
        let pitch = (WIDTH * 4) as usize;
        for line in field.lines {
            let Some(picture_row) = line.raster.checked_sub(FIRST_RASTER) else {
                continue;
            };
            let row = match parity {
                Parity::Progressive => usize::from(picture_row),
                Parity::Even => usize::from(picture_row) * 2,
                Parity::Odd => usize::from(picture_row) * 2 + 1,
            };
            let Some(row) = self.image.pixels.chunks_exact_mut(pitch).nth(row) else {
                continue;
            };
            row.fill(0);
            let spans = field
                .spans
                .iter()
                .skip(line.first_span as usize)
                .take(line.span_count as usize);
            for span in spans {
                let (Ok(mut column), Ok(held)) = (
                    usize::try_from(span.start / PcfxTimebase::CLOCK),
                    usize::try_from(span.period / PcfxTimebase::CLOCK),
                ) else {
                    continue;
                };
                for &code in field
                    .codes
                    .iter()
                    .skip(span.first as usize)
                    .take(usize::from(span.count))
                {
                    let pixel = xrgb(code);
                    for target in row.chunks_exact_mut(4).skip(column).take(held) {
                        target.copy_from_slice(&pixel);
                    }
                    column = column.saturating_add(held);
                }
            }
        }
        self.info = Some(info);
    }
}

fn xrgb(code: PixelCode) -> [u8; 4] {
    let [r, g, b] = match PcfxSample::decode(code) {
        Some(PcfxSample::Yuv([y, u, v])) => Yuv::new(y, u, v).to_rgb(),
        Some(PcfxSample::Blank) | None => [0; 3],
    };
    u32::from_be_bytes([0, r, g, b]).to_ne_bytes()
}

fn blank(height: u32) -> HostedRewindPicture {
    HostedRewindPicture {
        width: WIDTH,
        height,
        pitch: WIDTH * 4,
        format: PixelFormat::Xrgb8888,
        aspect: ASPECT,
        pixels: vec![0; (WIDTH * height * 4) as usize].into_boxed_slice(),
    }
}

pub(super) fn project(info: av::FieldInfo) -> FieldInfo {
    FieldInfo {
        index: info.index,
        start: Time::pcfx(info.start),
        end: Time::pcfx(info.end),
        parity: info.parity,
        aligned: info.aligned,
        start_cut: info.start_cut,
        complete: info.complete,
        standard: info.standard,
        aperture: info.aperture,
    }
}

/// The field being captured and the A/V emitted before the current cut.
#[derive(Clone)]
pub(super) struct Capture {
    pub(super) field: PcfxField,
    lines: Box<[SourceLine]>,
    spans: Box<[SourceSpan]>,
    codes: Box<[PixelCode]>,
    pub(super) prefix: Option<FieldPrefix>,
    pub(super) pcm: Pcm,
}

impl Capture {
    pub(super) fn new(field: PcfxField, first: u64) -> Self {
        Self {
            field,
            lines: vec![SourceLine::default(); LINES].into_boxed_slice(),
            spans: vec![SourceSpan::default(); SPANS].into_boxed_slice(),
            codes: vec![PixelCode(0); CODES].into_boxed_slice(),
            prefix: None,
            pcm: Pcm {
                first,
                frames: Vec::with_capacity(1_024),
            },
        }
    }

    pub(super) fn reset(&mut self, field: PcfxField, first: u64) {
        self.field = field;
        self.prefix = None;
        self.pcm.first = first;
        self.pcm.frames.clear();
    }

    pub(super) fn sinks(&mut self) -> (FieldWriter<'_>, &mut Pcm) {
        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        if let Some(prefix) = self.prefix {
            writer.resume(prefix);
        }
        (writer, &mut self.pcm)
    }
}

/// One output mark covers the native video prefix and PCM from the same cut.
pub(super) struct DebugOutput<'a> {
    pub(super) video: FieldWriter<'a>,
    pub(super) pcm: &'a mut Pcm,
}

impl av::FrameSink for DebugOutput<'_> {
    fn span(&mut self, span: av::Span, codes: &[PixelCode]) {
        av::FrameSink::span(&mut self.video, span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: av::Span, codes: &[PixelCode]) {
        av::FrameSink::raster_span(&mut self.video, origin, span, codes);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        av::AudioSink::push(self.pcm, batch);
    }
}

impl top_core::pcfx::PcfxOutput for DebugOutput<'_> {
    type Mark = (FieldPrefix, usize);

    fn mark(&self) -> Self::Mark {
        (self.video.prefix(), self.pcm.frames.len())
    }

    fn rewind(&mut self, (prefix, len): Self::Mark) {
        self.video.resume(prefix);
        self.pcm.frames.truncate(len);
    }
}

#[derive(Clone)]
pub(super) struct Pcm {
    pub(super) first: u64,
    pub(super) frames: Vec<[i16; 2]>,
}

impl av::AudioSink for Pcm {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        debug_assert_eq!(batch.first, self.first + self.frames.len() as u64);
        self.frames.extend_from_slice(batch.frames);
    }
}

impl Pcm {
    pub(super) fn batch(&self) -> PcmBatch<'_> {
        PcmBatch {
            first: self.first,
            rate: SAMPLE_RATE,
            frames: &self.frames,
        }
    }
}

pub(super) fn digests(field: &Field<'_>, pcm: &Pcm) -> Option<FrameDigests> {
    Some(FrameDigests {
        vid2: field.digest()?,
        aud1: av::audio_digest(pcm.first, &pcm.frames)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::av::{Aperture, VideoStandard};

    const CLOCK: u64 = PcfxTimebase::CLOCK;
    const PITCH: usize = WIDTH as usize * 4;

    #[test]
    fn holds_slow_samples_and_weaves_odd_and_even_rows() {
        let progressive = Field {
            info: top_core::av::FieldInfo {
                index: 0,
                complete: true,
                aperture: Aperture::FullRaster,
                standard: VideoStandard::Ntsc,
                start: 0,
                end: 100,
                parity: Parity::Progressive,
                aligned: true,
                start_cut: None,
            },
            source: av::SourceId::PcfxMixer,
            lines: &[SourceLine {
                raster: 22,
                origin: 0,
                first_span: 0,
                span_count: 1,
            }],
            spans: &[SourceSpan {
                start: 0,
                period: 4 * CLOCK,
                count: 2,
                first: 0,
            }],
            codes: &[
                PcfxSample::Yuv([20, 128, 128]).encode(),
                PcfxSample::Yuv([40, 128, 128]).encode(),
            ],
            select: &[],
        };
        let mut surface = PcfxPresentation::new();
        surface.render(&progressive, project(progressive.info));
        let frame = surface.frame();
        assert_eq!(
            (frame.width, frame.height, frame.aspect),
            (1024, 240, ASPECT)
        );
        assert_eq!(frame.pixels[..16], 0x0014_1414_u32.to_ne_bytes().repeat(4));
        assert_eq!(frame.pixels[16..20], 0x0028_2828_u32.to_ne_bytes());

        let mut even = progressive;
        even.info.parity = Parity::Even;
        surface.render(&even, project(even.info));
        let mut odd = even;
        odd.info.parity = Parity::Odd;
        odd.spans = &[SourceSpan {
            start: 0,
            period: CLOCK,
            count: 2,
            first: 0,
        }];
        let odd_codes = [
            PcfxSample::Yuv([60, 128, 128]).encode(),
            PcfxSample::Blank.encode(),
        ];
        odd.codes = &odd_codes;
        surface.render(&odd, project(odd.info));
        let frame = surface.frame();
        assert_eq!(
            (frame.width, frame.height, frame.aspect),
            (1024, 480, ASPECT)
        );
        assert_eq!(frame.pixels[..4], 0x0014_1414_u32.to_ne_bytes());
        assert_eq!(
            frame.pixels[PITCH..PITCH + 4],
            0x003c_3c3c_u32.to_ne_bytes()
        );
        assert_eq!(frame.pixels[PITCH + 4..PITCH + 8], [0; 4]);
    }
}
