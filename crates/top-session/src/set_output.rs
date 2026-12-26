// SPDX-License-Identifier: MPL-2.0
//! Software raster and PCM staging for ROM-set machines.
use crate::HostedRewindPicture;
use alloc::{boxed::Box, vec::Vec};
use top_core::arcade::Sink;
use top_host_api::{FrameRef, Ratio};
pub(crate) struct Output {
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) aspect: Ratio,
    pub(crate) pixels: Box<[u8]>,
    pub(crate) samples: Vec<[i16; 2]>,
}
impl Sink for Output {
    fn frame_with_width(&mut self, tick: u64, pixels: &[u32], width: u16) {
        self.width = width;
        Sink::frame(self, tick, pixels);
    }
    fn frame(&mut self, _: u64, pixels: &[u32]) {
        for (out, pixel) in self.pixels.chunks_exact_mut(4).zip(pixels) {
            out.copy_from_slice(&pixel.to_ne_bytes());
        }
    }
    fn audio(&mut self, _: u64, sample: [i16; 2]) {
        self.samples.push(sample);
    }
}
impl Output {
    pub(crate) fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: self.width.into(),
            height: self.height.into(),
            // A narrow active area retains the full backing stride.
            pitch: u32::try_from(self.pixels.len() / usize::from(self.height)).unwrap(),
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: self.aspect,
            field: None,
        }
    }
    pub(crate) fn store(&self) -> HostedRewindPicture {
        HostedRewindPicture::copy_of(&self.frame())
    }
    pub(crate) fn restore_rgb(&mut self, rgb: &[u8]) {
        for (out, incoming) in self.pixels.chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
            out.copy_from_slice(
                &u32::from_be_bytes([255, incoming[0], incoming[1], incoming[2]]).to_ne_bytes(),
            );
        }
    }
    pub(crate) fn restore(&mut self, picture: Option<&HostedRewindPicture>) {
        if let Some(p) = picture.filter(|p| p.pixels.len() == self.pixels.len()) {
            self.pixels.copy_from_slice(&p.pixels);
        } else {
            self.pixels.fill(0);
        }
    }
}
