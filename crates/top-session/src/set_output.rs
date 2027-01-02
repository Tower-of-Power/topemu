// SPDX-License-Identifier: MPL-2.0
//! Software raster and PCM staging for ROM-set machines.
use crate::HostedRewindPicture;
use alloc::{boxed::Box, vec::Vec};
use top_core::arcade::{ScreenOrientation, Sink, debug::Retain};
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
    fn frame_with_width(&mut self, tick: u64, pixels: &[u32], width: u16) {
        // A System 32 crop retains its full surface. CPS-3 switches
        // between two packed rasters with different row strides.
        if pixels.len() != self.pixels.len() / 4 {
            self.resize_cps3(width);
        }
        self.width = width;
        Sink::frame(self, tick, pixels);
    }
    fn frame(&mut self, _: u64, pixels: &[u32]) {
        self.paint(pixels.iter().copied());
    }
    fn audio(&mut self, _: u64, sample: [i16; 2]) {
        self.samples.push(sample);
    }
}
/// A raster comes only at the end of a frame, where no run goes back.
impl Retain for Output {
    type Mark = usize;

    fn mark(&self) -> usize {
        self.samples.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.samples.truncate(*mark);
    }
}
impl Output {
    pub(crate) fn resize_cps3(&mut self, width: u16) {
        if self.width != width {
            self.width = width;
            self.pixels = alloc::vec![0; usize::from(width) * usize::from(self.height) * 4].into();
            let (n, d) = if width == top_core::arcade::drivers::cps3::MAX_WIDTH {
                (16, 9)
            } else {
                (4, 3)
            };
            self.aspect = Ratio {
                numerator: n,
                denominator: core::num::NonZeroU64::new(d).unwrap(),
            };
        }
    }

    // A narrow active area retains the full backing stride.
    pub(crate) fn pitch(&self) -> u32 {
        u32::try_from(self.pixels.len() / usize::from(self.height)).unwrap()
    }

    pub(crate) fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: self.width.into(),
            height: self.height.into(),
            pitch: self.pitch(),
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

    // Live and restored rasters are both in scan order. Reflect or rotate
    // the complete backing surface before exposing the current crop.
    fn paint(&mut self, pixels: impl Iterator<Item = u32>) {
        let height = usize::from(self.height);
        let width = self.pixels.len() / (4 * height);
        let last_line = (height - 1) * width;
        let up = width.wrapping_neg();
        // The place of the first dot, the way to the next dot and to the
        // next line of the scan, and the dots of that line.
        let (first, dot, line, dots) = match self.orientation {
            ScreenOrientation::Rot0 => (0, 1, width, width),
            ScreenOrientation::Rot90 => (last_line, up, 1, height),
            ScreenOrientation::Rot180 => (last_line + width - 1, usize::MAX, up, width),
            ScreenOrientation::Rot270 => (width - 1, width, usize::MAX, height),
            ScreenOrientation::FlipY => (last_line, 1, up, width),
            ScreenOrientation::Rot90FlipX => (last_line + width - 1, up, usize::MAX, height),
        };
        let (mut start, mut at, mut left) = (first, first, dots);
        for pixel in pixels {
            self.pixels[at * 4..at * 4 + 4].copy_from_slice(&pixel.to_ne_bytes());
            left -= 1;
            if left == 0 {
                start = start.wrapping_add(line);
                (at, left) = (start, dots);
            } else {
                at = at.wrapping_add(dot);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::NonZeroU64;

    /// The picture a player sees when the machine scans `123` and then `456`.
    fn shown(orientation: ScreenOrientation, width: u16, height: u16) -> Vec<u32> {
        let mut output = Output {
            width,
            height,
            aspect: Ratio {
                numerator: 1,
                denominator: NonZeroU64::MIN,
            },
            orientation,
            pixels: alloc::vec![0; 6 * 4].into(),
            samples: Vec::new(),
        };
        Sink::frame(&mut output, 0, &[1, 2, 3, 4, 5, 6]);
        let pixels = output.pixels.chunks_exact(4);
        pixels
            .map(|pixel| u32::from_ne_bytes(pixel.try_into().unwrap()))
            .collect()
    }

    #[test]
    fn a_turned_monitor_puts_every_corner_where_its_orientation_says() {
        use ScreenOrientation::{FlipY, Rot0, Rot90, Rot90FlipX, Rot180, Rot270};

        assert_eq!(shown(Rot0, 3, 2), [1, 2, 3, 4, 5, 6]);
        // Counterclockwise: MAME writes this turn as ROT270.
        assert_eq!(shown(Rot90, 2, 3), [3, 6, 2, 5, 1, 4]);
        assert_eq!(shown(Rot180, 3, 2), [6, 5, 4, 3, 2, 1]);
        // MAME writes this turn as ROT90.
        assert_eq!(shown(Rot270, 2, 3), [4, 1, 5, 2, 6, 3]);
        assert_eq!(shown(FlipY, 3, 2), [4, 5, 6, 1, 2, 3]);
        // The turn of `Rot90`, then left and right exchanged.
        assert_eq!(shown(Rot90FlipX, 2, 3), [6, 3, 5, 2, 4, 1]);
    }
}
