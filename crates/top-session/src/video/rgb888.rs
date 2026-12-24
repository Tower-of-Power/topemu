// SPDX-License-Identifier: MPL-2.0
//! Software pictures of sources whose codes are the colours
//! (`PixelLayout::Rgb888`, ADR-0063 §6): each dot becomes one pixel.

use top_core::av::Field;

/// Bytes of a pixel in the host picture.
const PIXEL_BYTES: u32 = 4;

/// The part of the raster that the player sees, in dots and lines.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Window {
    pub(crate) x: usize,
    pub(crate) y: usize,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Window {
    /// Bytes of a row, without padding.
    pub(crate) const fn pitch(self) -> u32 {
        self.width * PIXEL_BYTES
    }

    /// Paints the window into XRGB pixels without padding. `dot` is the
    /// length of a dot in ticks. What the source did not drive is black.
    pub(crate) fn paint(self, field: &Field<'_>, dot: u64, pixels: &mut [u8]) {
        pixels.fill(0);
        for line in field.lines {
            let Some(row) = usize::from(line.raster)
                .checked_sub(self.y)
                .and_then(|row| pixels.chunks_exact_mut(self.pitch() as usize).nth(row))
            else {
                continue;
            };
            let spans = field
                .spans
                .iter()
                .skip(line.first_span as usize)
                .take(line.span_count as usize);
            for span in spans {
                let Ok(column) = usize::try_from(span.start / dot) else {
                    continue;
                };
                let codes = field.codes.iter().skip(span.first as usize);
                let codes = codes
                    .take(usize::from(span.count))
                    .skip(self.x.saturating_sub(column));
                let columns = row.chunks_exact_mut(PIXEL_BYTES as usize);
                let columns = columns.skip(column.saturating_sub(self.x));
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
    }
}
