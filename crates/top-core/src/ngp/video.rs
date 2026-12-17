// SPDX-License-Identifier: MPL-2.0
//! Display output of the K1GE/K2GE. See the `top-k2ge` header.
use alloc::{boxed::Box, vec};
use top_k2ge::{HEIGHT, WIDTH};

/// The last finished image, line by line. A K1GE pixel is a shade 0..=7. A
/// K2GE pixel is a 12-bit RGB word. Convert with [`top_k2ge::rgb8`].
pub struct Frame {
    pixels: Box<[u16]>,
    lines: u64,
}

impl Frame {
    pub(super) fn new() -> Self {
        Self {
            pixels: vec![0; WIDTH * HEIGHT].into_boxed_slice(),
            lines: 0,
        }
    }

    pub(super) fn line(&mut self, line: u8, pixels: &[u16]) {
        if usize::from(line) >= HEIGHT {
            return;
        }
        let at = usize::from(line) * WIDTH;
        self.pixels[at..at + WIDTH].copy_from_slice(pixels);
        self.lines = self.lines.wrapping_add(1);
    }

    /// 160 × 152 pixels in row-major order.
    #[must_use]
    pub fn pixels(&self) -> &[u16] {
        &self.pixels
    }

    /// Lines finished since power-on or the last state load.
    #[must_use]
    pub fn lines(&self) -> u64 {
        self.lines
    }
}
