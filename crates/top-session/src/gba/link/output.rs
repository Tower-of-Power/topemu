// SPDX-License-Identifier: MPL-2.0
//! Per-seat raster assembly and confirmed output of one common slice.

use alloc::{sync::Arc, vec, vec::Vec};
use top_core::{
    av::{PcmBatch, PixelCode, Span},
    gba::{GbaCut, SeatId, link::GbaLinkOutput},
};
use top_host_api::{
    Aperture, FieldInfo, FrameLayout, FrameRef, Parity, PixelFormat, Time, VideoStandard,
};

use super::super::{ASPECT, FRAME_HEIGHT, FRAME_WIDTH, HEIGHT, PCM_RATE, WIDTH, rgb1555};
use crate::rewind::RewindPicture;

const ROW_BYTES: usize = WIDTH * 2;
const PIXEL_BYTES: usize = ROW_BYTES * HEIGHT;

#[derive(Clone, Debug)]
pub struct GbaLinkPicture {
    layout: FrameLayout,
    pixels: Vec<u8>,
}

impl GbaLinkPicture {
    #[must_use]
    pub fn frame(&self) -> FrameRef<'_> {
        self.layout.view(&self.pixels)
    }
}

#[derive(Clone, Debug, Default)]
pub struct GbaLinkSeatOutput {
    /// Each picture that closed before the slice end, in raster order.
    pub pictures: Vec<Arc<GbaLinkPicture>>,
    first_pcm: u64,
    pcm: Vec<[i16; 2]>,
}

impl GbaLinkSeatOutput {
    #[must_use]
    pub fn audio(&self) -> Option<top_host_api::PcmBatch<'_>> {
        (!self.pcm.is_empty()).then_some(top_host_api::PcmBatch {
            first: self.first_pcm,
            rate: PCM_RATE,
            frames: &self.pcm,
        })
    }
}

/// A confirmed half-open prefix. The seat array follows the launch order.
#[derive(Clone, Debug)]
pub struct GbaLinkSliceOutput {
    pub start: GbaCut,
    pub end: GbaCut,
    pub seats: Vec<GbaLinkSeatOutput>,
}

#[derive(Clone, Default)]
struct Raster {
    pixels: Vec<u8>,
    start: Option<GbaCut>,
    first: Option<GbaCut>,
    next: Option<usize>,
    dirty: bool,
}

impl Raster {
    fn new(start: Option<GbaCut>) -> Self {
        Self {
            start,
            next: Some(0),
            ..Self::default()
        }
    }

    fn span(&mut self, x: u16, span: Span, codes: &[PixelCode]) {
        let (x, y) = (usize::from(x), usize::from(span.raster));
        if y >= HEIGHT || x >= WIDTH || codes.len() > WIDTH - x {
            return;
        }
        self.dirty = true;
        self.first.get_or_insert(GbaCut::new(span.start));
        self.pixels.resize(PIXEL_BYTES, 0);
        let first = y * WIDTH + x;
        self.next = (self.next == Some(first)).then_some(first + codes.len());
        let target = &mut self.pixels[first * 2..][..codes.len() * 2];
        for (pixel, code) in target.chunks_exact_mut(2).zip(codes) {
            pixel.copy_from_slice(&rgb1555(*code));
        }
    }

    fn picture(
        &self,
        at: GbaCut,
        index: u64,
        aligned: bool,
        pixels: Vec<u8>,
    ) -> Arc<GbaLinkPicture> {
        let start = self.start.or(self.first).unwrap_or(at);
        let layout = FrameLayout {
            width: FRAME_WIDTH,
            height: FRAME_HEIGHT,
            pitch: FRAME_WIDTH * 2,
            format: PixelFormat::Rgb1555,
            aspect: ASPECT,
            field: Some(FieldInfo {
                start: start.into(),
                end: Time::from(at),
                index,
                parity: Parity::Progressive,
                aligned,
                start_cut: None,
                complete: aligned && self.start.is_some() && self.next == Some(WIDTH * HEIGHT),
                standard: VideoStandard::Ntsc,
                aperture: Aperture::FullRaster,
            }),
        };
        Arc::new(GbaLinkPicture { layout, pixels })
    }

    fn close(&mut self, at: GbaCut, index: u64) -> Option<Arc<GbaLinkPicture>> {
        let mut old = core::mem::replace(self, Self::new(Some(at)));
        let pixels = core::mem::take(&mut old.pixels);
        (!pixels.is_empty()).then(|| old.picture(at, index, true, pixels))
    }

    fn preview(&mut self, at: GbaCut, index: u64) -> Option<Arc<GbaLinkPicture>> {
        core::mem::take(&mut self.dirty)
            .then(|| self.picture(at, index, false, self.pixels.clone()))
    }
}

/// Retained complete pictures and incomplete raster prefixes. This is the
/// presentation state that belongs beside a machine rewind cut.
#[derive(Clone)]
pub(super) struct VideoState {
    rasters: Vec<Raster>,
    pub(super) last: Vec<Option<Arc<GbaLinkPicture>>>,
}

impl RewindPicture for VideoState {
    fn retained_bytes(&self) -> usize {
        self.rasters
            .iter()
            .map(|raster| raster.pixels.capacity())
            .sum::<usize>()
            + self
                .last
                .iter()
                .flatten()
                .map(|picture| picture.pixels.capacity())
                .sum::<usize>()
    }
}

#[derive(Clone)]
pub(super) struct Capture {
    pub(super) video: VideoState,
    seats: Vec<GbaLinkSeatOutput>,
}

impl Capture {
    pub(super) fn new(count: usize, start: Option<GbaCut>) -> Self {
        Self {
            video: VideoState {
                rasters: vec![Raster::new(start); count],
                last: vec![None; count],
            },
            seats: vec![GbaLinkSeatOutput::default(); count],
        }
    }

    pub(super) fn anchor(&mut self, at: GbaCut, index: u64, aligned: bool) {
        let raster = &mut self.video.rasters[0];
        let picture = if aligned {
            raster.close(at, index)
        } else {
            raster.preview(at, index)
        };
        self.publish(0, picture);
    }

    fn publish(&mut self, index: usize, picture: Option<Arc<GbaLinkPicture>>) {
        if let Some(picture) = picture {
            self.video.last[index] = Some(Arc::clone(&picture));
            self.seats[index].pictures.push(picture);
        }
    }

    pub(super) fn confirm(&mut self, start: GbaCut, end: GbaCut) -> GbaLinkSliceOutput {
        let seats = core::mem::replace(
            &mut self.seats,
            vec![GbaLinkSeatOutput::default(); self.video.last.len()],
        );
        GbaLinkSliceOutput { start, end, seats }
    }
}

impl GbaLinkOutput for Capture {
    fn positioned_span(&mut self, seat: SeatId, x: u16, span: Span, codes: &[PixelCode]) {
        self.video.rasters[usize::from(seat.0)].span(x, span, codes);
    }

    fn pcm(&mut self, seat: SeatId, batch: PcmBatch<'_>) {
        let out = &mut self.seats[usize::from(seat.0)];
        if out.pcm.is_empty() {
            out.first_pcm = batch.first;
        }
        out.pcm.extend_from_slice(batch.frames);
    }

    fn reset(&mut self, seat: SeatId, at: GbaCut) {
        self.video.rasters[usize::from(seat.0)] = Raster::new(Some(at));
    }

    fn field(&mut self, seat: SeatId, at: GbaCut, index: u64) {
        let i = usize::from(seat.0);
        let picture = self.video.rasters[i].close(at, index.saturating_sub(1));
        self.publish(i, picture);
    }
}
