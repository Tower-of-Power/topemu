// SPDX-License-Identifier: MPL-2.0
//! The colour, depth and stencil buffers of a surface, the pixels that may be drawn, and
//! `glClear` (§4.1.2, §4.2.3).

use alloc::vec;
use alloc::vec::Vec;

use top_state::StateError;

use crate::consts::{clear_bit, error};
use crate::heap::{Full, Heap, Kind, Record, Table};
use crate::limits::{DEPTH_BITS, STENCIL_MASK};
use crate::output::{store, to_fixed};
use crate::raster::Bounds;
use crate::state::Context;

/// The largest depth a pixel can hold; it stands for 1.
pub const DEPTH_MAX: u32 = (1 << DEPTH_BITS) - 1;

/// What the buffers hold for one pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pixel {
    /// Red, green and blue in 5:6:5, red in the upper bits.
    pub color: u16,
    pub depth: u16,
    /// Only the bits of [`crate::limits::STENCIL_MASK`].
    pub stencil: u8,
}

/// The three buffers. Row 0 is the lowest one of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Framebuffer {
    width: u32,
    height: u32,
    pixels: Vec<Pixel>,
}

impl Framebuffer {
    /// Buffers full of zeros (crate header, rule 29).
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let [columns, rows] = [width, height].map(|n| usize::try_from(n).unwrap_or(0));
        Self {
            width,
            height,
            pixels: vec![Pixel::default(); columns.saturating_mul(rows)],
        }
    }

    /// Width and height in pixels.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    /// All pixels, row by row from the lowest one.
    #[must_use]
    pub fn pixels(&self) -> &[Pixel] {
        &self.pixels
    }

    /// The pixel at a place of the window, if the surface has it.
    pub fn pixel_mut(&mut self, x: i32, y: i32) -> Option<&mut Pixel> {
        let [x, y] = [u32::try_from(x).ok()?, u32::try_from(y).ok()?];
        if x >= self.width {
            return None;
        }
        let [x, y, width] = [x, y, self.width].map(|n| usize::try_from(n).ok());
        self.pixels.get_mut(y?.checked_mul(width?)? + x?)
    }
}

/// The bits of a stencil value in its byte.
const STENCIL_BYTE: u8 = STENCIL_MASK.to_le_bytes()[0];
/// Bytes of a pixel in the memory of the driver: colour, depth and stencil, each in a buffer of
/// its own, in this order.
const PIXEL_BYTES: usize = 5;

/// Give the surface memory for this size, or none, instead of what it has.
///
/// # Errors
/// [`Full`] when there is no room; then nothing has changed.
pub(crate) fn claim(heap: &mut Heap, size: Option<[u32; 2]>) -> Result<(), Full> {
    let old = heap.table().find(Kind::Surface).map(|(slot, _)| slot);
    let new = match size {
        Some(size) => Some(surface_record(size).ok_or(Full)?),
        None => None,
    };
    heap.replace(old.as_slice(), new.as_slice())?;
    Ok(())
}

fn surface_record([width, height]: [u32; 2]) -> Option<Record> {
    let len = u64::from(width) * u64::from(height);
    Some(Record {
        kind: Kind::Surface,
        len: u32::try_from(len.checked_mul(PIXEL_BYTES as u64)?).ok()?,
        info: [width, height, 0, 0, 0, 0, 0, 0],
        ..Record::default()
    })
}

impl Framebuffer {
    /// Write the buffers to the memory of the surface. Drawing changes this structure alone, so
    /// this has to come before the memory is saved. Rows that are the same stay untouched.
    /// False when the surface has no memory of this size.
    pub fn settle(&self, heap: &mut Heap) -> bool {
        let Some((slot, record)) = heap.table().find(Kind::Surface) else {
            return false;
        };
        if record.info[..2] != self.size() {
            return false;
        }
        let row = (self.width as usize).max(1);
        let buffers = [
            self.pixels
                .iter()
                .flat_map(|p| p.color.to_le_bytes())
                .collect(),
            self.pixels
                .iter()
                .flat_map(|p| p.depth.to_le_bytes())
                .collect(),
            self.pixels.iter().map(|p| p.stencil).collect::<Vec<u8>>(),
        ];
        let mut at = 0;
        for bytes in buffers.iter().flat_map(|buffer| buffer.chunks(row)) {
            let held = heap.data(&record).get(at..at + bytes.len());
            if held != Some(bytes) {
                heap.store(slot, at, bytes);
            }
            at += bytes.len();
        }
        true
    }

    /// The buffers that the memory of the surface holds, or `None` when there is no surface.
    #[must_use]
    pub fn load(heap: &Heap) -> Option<Self> {
        let (_, record) = heap.table().find(Kind::Surface)?;
        let data = heap.data(&record);
        let count = data.len() / PIXEL_BYTES;
        let (color, rest) = data.split_at_checked(2 * count)?;
        let (depth, stencil) = rest.split_at_checked(2 * count)?;
        let word = |bytes: &[u8]| u16::from_le_bytes([bytes[0], bytes[1]]);
        let pixels = color
            .chunks_exact(2)
            .zip(depth.chunks_exact(2))
            .zip(stencil);
        let [width, height, ..] = record.info;
        Some(Self {
            width,
            height,
            pixels: pixels
                .map(|((color, depth), stencil)| Pixel {
                    color: word(color),
                    depth: word(depth),
                    stencil: *stencil & STENCIL_BYTE,
                })
                .collect(),
        })
    }

    /// Whether a table has at most one surface, and that a possible one.
    pub(crate) fn check(table: Table) -> Result<(), StateError> {
        let mut surfaces = table
            .records()
            .filter(|(_, record)| record.kind == Kind::Surface);
        let good = surfaces.next().is_none_or(|(_, record)| {
            let [width, height, ..] = record.info;
            surface_record([width, height]) == Some(Record { at: 0, ..record })
        });
        if good && surfaces.next().is_none() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

impl Context {
    /// The pixels that may be drawn: those of the surface that pass the scissor test.
    #[must_use]
    pub fn bounds(&self, framebuffer: &Framebuffer) -> Bounds {
        let [width, height] = framebuffer
            .size()
            .map(|size| i32::try_from(size).unwrap_or(i32::MAX));
        if !self.fragment.scissor_enabled {
            return Bounds {
                x: 0..width,
                y: 0..height,
            };
        }
        let [left, bottom, columns, rows] = self.fragment.scissor;
        let cut = |start: i32, length: i32, size: i32| {
            start.clamp(0, size)..start.saturating_add(length).clamp(0, size)
        };
        Bounds {
            x: cut(left, columns, width),
            y: cut(bottom, rows, height),
        }
    }

    /// `glClear`. The scissor, dithering and the write masks apply.
    pub fn clear(&mut self, framebuffer: &mut Framebuffer, buffers: u32) {
        const ALL: u32 = clear_bit::COLOR | clear_bit::DEPTH | clear_bit::STENCIL;
        if buffers & !ALL != 0 {
            return self.record_error(error::INVALID_VALUE);
        }
        let state = &self.fragment;
        let [red, green, blue, _] = state.clear_color.map(|c| to_fixed(c, 255));
        let depth = store(to_fixed(state.clear_depth, DEPTH_MAX));
        let stencil = u32::try_from(state.clear_stencil).unwrap_or(0);
        let Bounds { x, y } = self.bounds(framebuffer);
        for y in y {
            for x in x.clone() {
                let Some(pixel) = framebuffer.pixel_mut(x, y) else {
                    continue;
                };
                if buffers & clear_bit::COLOR != 0 {
                    let color = state.narrow([red, green, blue], x, y);
                    pixel.color = state.masked_color(pixel.color, color);
                }
                if buffers & clear_bit::DEPTH != 0 && state.depth_mask {
                    pixel.depth = depth;
                }
                if buffers & clear_bit::STENCIL != 0 {
                    pixel.stencil = state.masked_stencil(pixel.stencil, stencil);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
