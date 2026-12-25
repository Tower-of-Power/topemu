// SPDX-License-Identifier: MPL-2.0
//! `glReadPixels` (§4.3.1; crate header, rules 36 and 37).

use alloc::vec::Vec;

use crate::consts::{data_type, error, format};
use crate::framebuffer::Framebuffer;
use crate::limits::MACHINE_BYTES;
use crate::output::unpack;
use crate::state::Context;
use crate::texture::{layout, resize, row_stride};

impl Framebuffer {
    /// The colour of a place of the window in 5:6:5, black outside the surface.
    pub(crate) fn color_at(&self, x: i64, y: i64) -> u16 {
        let [width, height] = self.size().map(i64::from);
        if !(0..width).contains(&x) || !(0..height).contains(&y) {
            return 0;
        }
        usize::try_from(y * width + x)
            .ok()
            .and_then(|place| self.pixels().get(place))
            .map_or(0, |pixel| pixel.color)
    }
}

impl Context {
    /// `glReadPixels` of the rectangle `area`: x, y, width and height. `emit` is called once for
    /// each row, from the lowest one, with the place of its first byte and its bytes. The bytes
    /// between two rows are not written.
    pub fn read_pixels(
        &mut self,
        framebuffer: &Framebuffer,
        area: [i32; 4],
        format: u32,
        kind: u32,
        mut emit: impl FnMut(usize, &[u8]),
    ) {
        let bytes = match (format, kind) {
            (format::RGBA, data_type::UNSIGNED_BYTE) => 4,
            (format::RGB, data_type::UNSIGNED_SHORT_5_6_5) => 2,
            _ => {
                let code = layout(format, kind)
                    .err()
                    .unwrap_or(error::INVALID_OPERATION);
                return self.record_error(code);
            }
        };
        let [x, y] = [area[0], area[1]].map(i64::from);
        let [Ok(width), Ok(height)] = [area[2], area[3]].map(usize::try_from) else {
            return self.record_error(error::INVALID_VALUE);
        };
        if width == 0 || height == 0 {
            return;
        }
        let row_bytes = width.saturating_mul(bytes);
        if row_bytes.saturating_mul(height) > MACHINE_BYTES {
            return self.record_error(error::OUT_OF_MEMORY);
        }
        let stride = row_stride(row_bytes, self.misc.pack_alignment);
        let mut row = Vec::with_capacity(row_bytes);
        for (n, y) in (0..height).zip(y..) {
            row.clear();
            for (_, x) in (0..width).zip(x..) {
                let color = framebuffer.color_at(x, y);
                if bytes == 2 {
                    row.extend(color.to_le_bytes());
                } else {
                    row.extend(octets(color));
                }
            }
            emit(n * stride, &row);
        }
    }
}

/// A 5:6:5 colour as red, green, blue and alpha of 8 bits (table 4.4).
fn octets(color: u16) -> [u8; 4] {
    let [red, green, blue] = unpack(color).map(|value| u8::try_from(value).unwrap_or(0));
    [
        resize(red, 5, 8),
        resize(green, 6, 8),
        resize(blue, 5, 8),
        u8::MAX,
    ]
}

#[cfg(test)]
mod tests;
