// SPDX-License-Identifier: MPL-2.0
//! Software raster and PCM staging for ROM-set machines.
use crate::HostedRewindPicture;
use alloc::{boxed::Box, vec::Vec};
use top_core::arcade::{ScreenOrientation, Sink};
use top_host_api::{FrameRef, Ratio};
pub(crate) struct Output {
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) aspect: Ratio,
    pub(crate) orientation: ScreenOrientation,
    pub(crate) pixels: Box<[u8]>,
    pub(crate) samples: Vec<[i16; 2]>,
}
impl Sink for Output {
    fn frame(&mut self, _: u64, pixels: &[u32]) {
        self.paint(pixels.iter().copied());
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
            pitch: u32::from(self.width) * 4,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: self.aspect,
            field: None,
        }
    }
    pub(crate) fn store(&self) -> HostedRewindPicture {
        HostedRewindPicture::copy_of(&self.frame())
    }
    pub(crate) fn restore_rgb(&mut self, rgb: &[u8]) {
        self.paint(
            rgb.chunks_exact(3)
                .map(|pixel| u32::from_be_bytes([255, pixel[0], pixel[1], pixel[2]])),
        );
    }

    // Live and restored rasters are both in scan order. Width and height
    // are the final cabinet dimensions after rotation.
    fn paint(&mut self, pixels: impl Iterator<Item = u32>) {
        let width = usize::from(self.width);
        let height = usize::from(self.height);
        for (i, pixel) in pixels.enumerate() {
            let dest = match self.orientation {
                ScreenOrientation::Rot0 => i,
                ScreenOrientation::Rot90 => (height - 1 - i % height) * width + i / height,
                ScreenOrientation::Rot180 => width * height - 1 - i,
                ScreenOrientation::Rot270 => (i % height) * width + width - 1 - i / height,
            };
            self.pixels[dest * 4..dest * 4 + 4].copy_from_slice(&pixel.to_ne_bytes());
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
