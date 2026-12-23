// SPDX-License-Identifier: MPL-2.0
//! Integer projection of CLIO's ADR-0030 encoder-input raster.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    av::{self, Field, FieldPrefix, FieldWriter, PixelCode, SourceLine, SourceSpan},
    tdo::{TDO_VIDEO_CODES_CAP, TDO_VIDEO_LINES_CAP, TDO_VIDEO_SPANS_CAP, TdoField, prelude::*},
};
use top_host_api::{FieldInfo, FrameRef, PcmBatch, PixelFormat, Ratio, Time, VideoStandard};
use top_state::Xxh64;

use crate::{FrameDigests, HostedRewindPicture};

pub const TDO_RGB_REVISION: u8 = 1;

pub(super) const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};

/// The retained software projection of a 3DO encoder field.
#[derive(Clone)]
pub struct TdoPresentation {
    pub(super) image: HostedRewindPicture,
    pub(super) info: Option<FieldInfo>,
}

impl TdoPresentation {
    #[must_use]
    pub fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            field: self.info.as_ref(),
            ..self.image.as_frame()
        }
    }

    pub(super) fn render(&mut self, field: &Field<'_>, dot: u64) {
        let (width, height) = dimensions(field.info.standard);
        let pitch = width * 4;
        if self.image.width != width || self.image.height != height {
            self.image = new_image(width, height);
        }
        let pitch = pitch as usize;
        self.image.pixels.fill(0);
        for line in field.lines {
            let Some(row) = self
                .image
                .pixels
                .chunks_exact_mut(pitch)
                .nth(usize::from(line.raster))
            else {
                continue;
            };
            let first = line.first_span as usize;
            let spans = field
                .spans
                .iter()
                .skip(first)
                .take(line.span_count as usize);
            for span in spans {
                let first = span.first as usize;
                let codes = field.codes.iter().skip(first).take(usize::from(span.count));
                let Ok(column) = usize::try_from(span.start / dot) else {
                    continue;
                };
                let columns = row.chunks_exact_mut(4).skip(column);
                for (pixel, code) in columns.zip(codes) {
                    let rgb = if code.0 & 0x8000_0000 == 0 {
                        code.0 & 0x00ff_ffff
                    } else {
                        0
                    };
                    pixel.copy_from_slice(&rgb.to_ne_bytes());
                }
            }
        }
        self.info = Some(project(field.info));
    }
}

impl super::TdoSession {
    /// Project the SDK gun coordinate origin and horizontal sweep onto the
    /// retained encoder raster. The PBUS device still validates the hit time.
    ///
    /// # Panics
    /// Never panics. The fixed timer rate is nonzero and raster divisors are checked.
    #[must_use]
    pub fn gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let frame = self.retained_picture()?;
        // Match the catalogue calibration in the PBUS spec and gun timing model.
        let (origin, sweep, columns) = if self.video_standard() == VideoStandard::Pal {
            (58_995_u64, 1051_u64, 388)
        } else {
            (12_835, 1030, 320)
        };
        let timing = self.system.tdo_timebase();
        let counter = timing.ticks_per_second() / 20_000_000;
        let dot = u64::from(timing.dot());
        let line = u64::from(frame.width);
        let start = (origin * counter).checked_div(dot)?;
        let x = u32::try_from(start.checked_rem(line)?).ok()?;
        let y = u32::try_from(start.checked_div(line)?).ok()?;
        let width = u32::try_from((sweep * counter).checked_div(dot)?).ok()?;
        let height = frame.height.saturating_sub(y);
        Some(top_host_api::GunGeometry {
            source: [frame.width, frame.height],
            active: [x, y, width.min(frame.width.saturating_sub(x)), height],
            beam: [columns, u16::try_from(height).ok()?],
        })
    }
}

pub(super) fn dimensions(standard: VideoStandard) -> (u32, u32) {
    if standard == VideoStandard::Pal {
        (944, 313)
    } else {
        (780, 263)
    }
}

pub(super) fn new_image(width: u32, height: u32) -> HostedRewindPicture {
    HostedRewindPicture {
        width,
        height,
        pitch: width * 4,
        format: PixelFormat::Xrgb8888,
        aspect: ASPECT,
        pixels: vec![0; (width * height * 4) as usize].into_boxed_slice(),
    }
}

pub(super) fn project(info: av::FieldInfo) -> FieldInfo {
    FieldInfo {
        index: info.index,
        start: Time::tdo(info.start),
        end: Time::tdo(info.end),
        parity: info.parity,
        aligned: info.aligned,
        start_cut: info.start_cut,
        complete: info.complete,
        standard: info.standard,
        aperture: info.aperture,
    }
}

#[derive(Clone)]
pub(super) struct Capture {
    pub(super) field: TdoField,
    lines: Box<[SourceLine]>,
    spans: Box<[SourceSpan]>,
    codes: Box<[PixelCode]>,
    pub(super) prefix: Option<FieldPrefix>,
    pub(super) pcm: Pcm,
}

impl Capture {
    pub(super) fn new(field: TdoField, first: u64) -> Self {
        Self {
            field,
            lines: vec![SourceLine::default(); TDO_VIDEO_LINES_CAP].into_boxed_slice(),
            spans: vec![SourceSpan::default(); TDO_VIDEO_SPANS_CAP].into_boxed_slice(),
            codes: vec![PixelCode(0); TDO_VIDEO_CODES_CAP].into_boxed_slice(),
            prefix: None,
            pcm: Pcm {
                first,
                frames: Vec::with_capacity(1_000),
            },
        }
    }

    pub(super) fn reset(&mut self, field: TdoField, first: u64) {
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
            rate: Ratio {
                numerator: u64::from(top_core::tdo::AUDIO_RATE),
                denominator: NonZeroU64::MIN,
            },
            frames: &self.frames,
        }
    }
}

pub(super) fn digests(field: &Field<'_>, pcm: &Pcm) -> Option<FrameDigests> {
    let mut vid2 = Xxh64::new(0);
    field.write_vid2(&mut vid2)?;
    Some(FrameDigests {
        vid2: vid2.finish(),
        aud1: av::audio_digest(pcm.first, &pcm.frames)?,
    })
}
